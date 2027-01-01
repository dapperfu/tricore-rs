//! The GDB remote serial protocol, without a transport.
//!
//! The owner of the connection passes received bytes to [`GdbStub::receive`] and sends what it
//! returns. While [`GdbStub::status`] is `Running` it also calls [`GdbStub::poll`], and reads its
//! input without blocking in between:
//!
//! ```text
//! loop {
//!     let bytes = if stub.status() == Status::Running { try_read() } else { read() };
//!     send(stub.receive(target, &bytes));
//!     send(stub.poll(target));
//! }
//! ```
//!
//! Each `poll` runs the target for one short slice, so an interrupt from the debugger takes
//! effect within one slice.

mod packet;
mod registers;
mod target;

pub use packet::MAX_PACKET;
pub use target::{BreakKind, Register, Resume, Stop, Target, TargetError};

use packet::{Framer, Input, encode, from_hex, number, split, to_hex};
use std::collections::{BTreeMap, VecDeque};

/// Packets kept while the program runs. A debugger sends none, except to interrupt.
const MAX_QUEUE: usize = 16;

const SIGINT: u8 = 2;
const SIGTRAP: u8 = 5;
const SIGABRT: u8 = 6;
/// GDB's number for "CPU time limit exceeded".
const SIGXCPU: u8 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Waiting for the debugger.
    Stopped,
    /// `poll` must be called.
    Running,
    /// The debugger left. The program may go on without it.
    Detached,
    /// The debugger asked to end the program.
    Killed,
}

/// Who wants a breakpoint. `Z0` and `Z1` use the same mechanism.
#[derive(Clone, Copy, Debug, Default)]
struct Owners {
    software: bool,
    hardware: bool,
}

/// What the debugger said it understands.
#[derive(Clone, Copy, Debug, Default)]
struct Client {
    swbreak: bool,
    hwbreak: bool,
    /// Errors as `E.text`.
    error_text: bool,
}

fn malformed() -> TargetError {
    TargetError::invalid("malformed packet")
}

/// The reply to a packet. `None` means that no reply is sent now.
type Reply = Result<Option<Vec<u8>>, TargetError>;

fn text(s: impl Into<String>) -> Reply {
    Ok(Some(s.into().into_bytes()))
}
fn ok() -> Reply {
    text("OK")
}

/// One debugging session with the cores of one device.
///
/// Purpose: Let GDB control a simulated device.
/// Rationale: Cores are threads, because GDB expects threads to share one address space.
/// Constraints: All cores stop together. A core cannot be held while another one runs.
/// Requirements: None
/// Plans: 55@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: Debugging with GDB, appendix "GDB Remote Serial Protocol"
#[derive(Debug, Default)]
pub struct GdbStub {
    framer: Framer,
    no_ack: bool,
    /// The last packet sent, for a retransmission.
    last: Vec<u8>,
    client: Client,
    /// Core for register and memory packets, and for `c` and `s`.
    general: usize,
    resume: usize,
    run: Option<Resume>,
    /// No slice has run since the debugger let the cores go.
    first: bool,
    queue: VecDeque<Vec<u8>>,
    /// Kind, address and length, as the debugger names them.
    breaks: BTreeMap<(BreakKind, u32, u32), Owners>,
    /// The last stop reply without its register part: signal and details.
    cause: Option<(u8, String)>,
    /// The user was told that no core can be held.
    told: bool,
    ended: Option<Status>,
}

impl GdbStub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn status(&self) -> Status {
        match (self.ended, self.run) {
            (Some(s), _) => s,
            (None, Some(_)) => Status::Running,
            (None, None) => Status::Stopped,
        }
    }

    /// Handles received bytes and returns the bytes to send. The bytes may split packets anywhere.
    pub fn receive(&mut self, target: &mut dyn Target, bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![];
        // At most one per call, so that a flood of requests cannot multiply the output.
        let mut resend = false;
        for b in bytes {
            if self.ended.is_some() {
                break;
            }
            match self.framer.push(*b) {
                None | Some(Input::Ack) => {}
                Some(Input::Nak) => resend |= !self.no_ack,
                Some(Input::Damaged) if self.no_ack => {
                    self.refuse(&TargetError::invalid("damaged packet"), &mut out);
                }
                Some(Input::Damaged) => out.push(b'-'),
                Some(Input::Interrupt) => {
                    // After a stop the interrupt came too late and has no reply.
                    if let Some(run) = self.run.take() {
                        let core = self.stepped(run);
                        self.stop(target, core, SIGINT, String::new(), &mut out);
                        self.drain(target, &mut out);
                    }
                }
                Some(Input::Packet(p)) => {
                    if !self.no_ack {
                        out.push(b'+');
                    }
                    if self.run.is_none() {
                        self.execute(target, &p, &mut out);
                    } else if self.queue.len() < MAX_QUEUE {
                        self.queue.push_back(p);
                    }
                }
            }
        }
        if resend {
            out.extend(&self.last);
        }
        out
    }

    /// Runs one slice if the debugger let the cores run. Returns the bytes to send.
    ///
    /// Purpose: Keep every call short, so that an interrupt is noticed.
    pub fn poll(&mut self, target: &mut dyn Target) -> Vec<u8> {
        let mut out = vec![];
        let (Some(run), None) = (self.run, self.ended) else {
            return out;
        };
        let first = std::mem::take(&mut self.first);
        match target.run(run, first) {
            Ok(None) => return out,
            Ok(Some(stop)) => {
                self.run = None;
                self.report(target, stop, run, &mut out);
            }
            Err(e) => {
                self.run = None;
                let fault = Stop::Fault {
                    core: self.stepped(run),
                    message: e.message,
                };
                self.report(target, fault, run, &mut out);
            }
        }
        self.drain(target, &mut out);
        out
    }

    /// Removes the breakpoints of this session. Call it when the connection is lost.
    pub fn release(&mut self, target: &mut dyn Target) {
        for (kind, address, len) in std::mem::take(&mut self.breaks).into_keys() {
            // There is nobody left to tell about a failure.
            let _ = target.clear_breakpoint(kind, address, len);
        }
        self.run = None;
        self.queue.clear();
    }

    fn end(&mut self, target: &mut dyn Target, status: Status) {
        self.release(target);
        self.ended = Some(status);
    }

    fn drain(&mut self, target: &mut dyn Target, out: &mut Vec<u8>) {
        while self.run.is_none() && self.ended.is_none() {
            let Some(p) = self.queue.pop_front() else {
                return;
            };
            self.execute(target, &p, out);
        }
    }

    fn send(&mut self, body: &[u8], out: &mut Vec<u8>) {
        self.last.clear();
        encode(body, &mut self.last);
        out.extend(&self.last);
    }

    fn refuse(&mut self, e: &TargetError, out: &mut Vec<u8>) {
        let body = if self.client.error_text {
            // GDB does not resolve escapes in this text.
            let plain = |c: char| (c.is_ascii_graphic() || c == ' ') && !"#$}*".contains(c);
            format!("E.{}", e.message.replace(|c| !plain(c), "_"))
        } else {
            format!("E{:02x}", e.code)
        };
        self.send(body.as_bytes(), out);
    }

    /// Prints text on the debugger's console.
    fn print(&mut self, s: &str, out: &mut Vec<u8>) {
        for part in s.as_bytes().chunks(MAX_PACKET / 2 - 1) {
            self.send(format!("O{}", to_hex(part)).as_bytes(), out);
        }
    }

    fn execute(&mut self, target: &mut dyn Target, p: &[u8], out: &mut Vec<u8>) {
        match self.dispatch(target, p, out) {
            Ok(Some(reply)) => self.send(&reply, out),
            Ok(None) => {}
            Err(e) => self.refuse(&e, out),
        }
    }

    /// Purpose: Answer one packet.
    /// Constraints: A packet that is not supported gets the empty reply, which tells the
    /// debugger to use something else.
    fn dispatch(&mut self, target: &mut dyn Target, p: &[u8], out: &mut Vec<u8>) -> Reply {
        let Some((command, rest)) = p.split_first() else {
            return text("");
        };
        let core = self.general;
        match command {
            b'?' => {
                let (signal, details) = self.cause.clone().unwrap_or((SIGTRAP, String::new()));
                text(stop_reply(target, core, signal, &details))
            }
            b'!' => ok(),
            b'g' => text(
                (0..registers::GENERAL)
                    .map(|n| register_text(target, core, n))
                    .collect::<String>(),
            ),
            b'G' => {
                let new = from_hex(rest).ok_or_else(malformed)?;
                let (words, tail) = new.as_chunks::<4>();
                if words.len() != registers::GENERAL || !tail.is_empty() {
                    return Err(malformed());
                }
                for (n, value) in words.iter().enumerate() {
                    let value = u32::from_le_bytes(*value);
                    // GDB sends all registers to change one of them.
                    if let Some(Some(r)) = registers::register(n)
                        && target.read_register(core, r).is_some_and(|v| v != value)
                    {
                        target.write_register(core, r, value)?;
                    }
                }
                ok()
            }
            b'p' => {
                let n = number(rest).ok_or_else(malformed)? as usize;
                registers::register(n).ok_or_else(|| no_register(n))?;
                text(register_text(target, core, n))
            }
            b'P' => {
                let (n, value) = split(rest, b'=').ok_or_else(malformed)?;
                let n = number(n).ok_or_else(malformed)? as usize;
                let value = from_hex(value).ok_or_else(malformed)?;
                let value: [u8; 4] = value.try_into().map_err(|_| malformed())?;
                let r = registers::register(n).flatten();
                let r = r.ok_or_else(|| no_register(n))?;
                target.write_register(core, r, u32::from_le_bytes(value))?;
                ok()
            }
            b'm' => {
                let (address, len) = range(rest)?;
                let mut data = vec![0; (len as usize).min(MAX_PACKET / 2)];
                // Debuggers read ahead in blocks, which may pass the end of a memory.
                let good = target.read_memory(core, address, &mut data);
                data.truncate(good);
                if data.is_empty() && len > 0 {
                    return Err(TargetError::new(14, "no memory can be read there"));
                }
                text(to_hex(&data))
            }
            b'M' | b'X' => {
                let (place, data) = split(rest, b':').ok_or_else(malformed)?;
                let (address, len) = range(place)?;
                let data = match command {
                    b'M' => from_hex(data).ok_or_else(malformed)?,
                    _ => data.to_vec(),
                };
                if data.len() != len as usize {
                    return Err(malformed());
                }
                // GDB probes for `X` with an empty write.
                if !data.is_empty() {
                    target.write_memory(core, address, &data)?;
                }
                ok()
            }
            b'Z' => self.insert(target, rest),
            b'z' => self.remove(target, rest),
            b'c' | b's' => self.resume_at(target, *command, rest),
            b'C' | b'S' => {
                let (signal, address) = split(rest, b';').unwrap_or((rest, b""));
                number(signal).ok_or_else(malformed)?;
                self.print("The signal was not passed on: a core has none.\n", out);
                self.resume_at(target, command.to_ascii_lowercase(), address)
            }
            b'H' => {
                let (op, id) = rest.split_first().ok_or_else(malformed)?;
                let core = thread(target, id)?;
                match op {
                    b'g' => self.general = core.unwrap_or(self.general),
                    b'c' => self.resume = core.unwrap_or(self.general),
                    _ => return text(""),
                }
                ok()
            }
            b'T' => match thread(target, rest)? {
                Some(_) => ok(),
                None => Err(malformed()),
            },
            b'k' => {
                self.end(target, Status::Killed);
                Ok(None)
            }
            b'D' => {
                self.end(target, Status::Detached);
                ok()
            }
            // The protocol defines no reply to a restart.
            b'R' => {
                self.reset(target)?;
                Ok(None)
            }
            b'v' => self.verbose(target, rest, out),
            b'q' => self.query(target, rest, out),
            b'Q' if rest == b"StartNoAckMode" => {
                self.no_ack = true;
                self.framer.ignore_checksum = true;
                ok()
            }
            _ => text(""),
        }
    }

    fn verbose(&mut self, target: &mut dyn Target, p: &[u8], out: &mut Vec<u8>) -> Reply {
        if p == b"Cont?" {
            return text("vCont;c;C;s;S");
        }
        if p.starts_with(b"Kill;") {
            self.end(target, Status::Killed);
            return ok();
        }
        let Some(actions) = p.strip_prefix(b"Cont;") else {
            return text("");
        };
        // The first action that names a core applies to it.
        let mut chosen: Vec<Option<u8>> = vec![None; target.cores()];
        for action in actions.split(|b| *b == b';') {
            let (what, id) = split(action, b':').unwrap_or((action, b"-1"));
            let (kind, signal) = what.split_first().ok_or_else(malformed)?;
            match kind {
                b'c' | b's' if signal.is_empty() => {}
                b'C' | b'S' => {
                    number(signal).ok_or_else(malformed)?;
                    self.print("The signal was not passed on: a core has none.\n", out);
                }
                _ => return Err(malformed()),
            }
            let only = thread(target, id)?;
            for (i, c) in chosen.iter_mut().enumerate() {
                if only.is_none_or(|t| t == i) {
                    c.get_or_insert(kind.to_ascii_lowercase());
                }
            }
        }
        if chosen.contains(&None) && !std::mem::replace(&mut self.told, true) {
            self.print(
                "The other cores run too: a single core cannot be held.\n",
                out,
            );
        }
        // One core steps and the others run on. When all may step, it is the selected one.
        let steps = |i: usize| chosen.get(i) == Some(&Some(b's'));
        let step = Some(self.general)
            .filter(|i| steps(*i))
            .or_else(|| (0..chosen.len()).find(|i| steps(*i)));
        self.go(step.map_or(Resume::Continue, Resume::Step));
        Ok(None)
    }

    fn query(&mut self, target: &mut dyn Target, p: &[u8], out: &mut Vec<u8>) -> Reply {
        let (name, rest) = split(p, b':').unwrap_or((p, b""));
        match name {
            b"Supported" => {
                let has = |f: &[u8]| rest.split(|b| *b == b';').any(|x| x == f);
                self.client = Client {
                    swbreak: has(b"swbreak+"),
                    hwbreak: has(b"hwbreak+"),
                    error_text: has(b"error-message+"),
                };
                let mut reply = format!(
                    "PacketSize={MAX_PACKET:x};QStartNoAckMode+;vContSupported+;swbreak+;hwbreak+;\
                     qXfer:features:read+;qXfer:threads:read+"
                );
                if self.client.error_text {
                    reply += ";error-message+";
                }
                text(reply)
            }
            b"C" => text(format!("QC{:x}", self.general + 1)),
            b"fThreadInfo" => {
                let ids: Vec<_> = (1..=target.cores()).map(|i| format!("{i:x}")).collect();
                text(format!("m{}", ids.join(",")))
            }
            b"sThreadInfo" => text("l"),
            b"Attached" => text("1"),
            // No symbol is needed.
            b"Symbol" => ok(),
            b"Xfer" => transfer(target, rest),
            _ => {
                if let Some(id) = p.strip_prefix(b"ThreadExtraInfo,") {
                    let core = thread(target, id)?.ok_or_else(malformed)?;
                    return text(to_hex(target.core_name(core).as_bytes()));
                }
                let Some(command) = p.strip_prefix(b"Rcmd,") else {
                    return text("");
                };
                let command = from_hex(command).ok_or_else(malformed)?;
                let command = String::from_utf8_lossy(&command);
                let answer = match command.trim() {
                    "reset" => {
                        self.reset(target)?;
                        "The device was reset. Use `maintenance flush register-cache` to see the \
                         new register values.\n"
                            .into()
                    }
                    other => target.monitor(self.general, other)?,
                };
                self.print(&answer, out);
                ok()
            }
        }
    }

    fn reset(&mut self, target: &mut dyn Target) -> Result<(), TargetError> {
        self.cause = None;
        target.reset()
    }

    fn go(&mut self, how: Resume) {
        self.run = Some(how);
        self.first = true;
    }

    fn resume_at(&mut self, target: &mut dyn Target, command: u8, address: &[u8]) -> Reply {
        if !address.is_empty() {
            let pc = number(address).ok_or_else(malformed)?;
            if let Some(Some(r)) = registers::register(registers::PC) {
                target.write_register(self.resume, r, pc)?;
            }
        }
        self.go(match command {
            b's' => Resume::Step(self.resume),
            _ => Resume::Continue,
        });
        Ok(None)
    }

    fn insert(&mut self, target: &mut dyn Target, p: &[u8]) -> Reply {
        let Some((key @ (kind, address, len), hardware)) = breakpoint(p)? else {
            return text("");
        };
        // The debugger may repeat a packet, so a second insertion changes nothing.
        if !self.breaks.contains_key(&key) {
            target.set_breakpoint(kind, address, len)?;
        }
        let owners = self.breaks.entry(key).or_default();
        owners.hardware |= hardware;
        owners.software |= !hardware;
        ok()
    }

    fn remove(&mut self, target: &mut dyn Target, p: &[u8]) -> Reply {
        let Some((key @ (kind, address, len), hardware)) = breakpoint(p)? else {
            return text("");
        };
        let Some(owners) = self.breaks.get_mut(&key) else {
            return ok();
        };
        match hardware {
            true => owners.hardware = false,
            false => owners.software = false,
        }
        if !owners.hardware && !owners.software {
            target.clear_breakpoint(kind, address, len)?;
            self.breaks.remove(&key);
        }
        ok()
    }

    /// The core that the user looks at after an event without a core of its own.
    fn stepped(&self, run: Resume) -> usize {
        match run {
            Resume::Step(i) => i,
            Resume::Continue => self.general,
        }
    }

    /// Tells GDB that a breakpoint was hit which it set itself.
    fn break_details(&self, target: &dyn Target, core: usize) -> &'static str {
        let pc = registers::register(registers::PC)
            .flatten()
            .and_then(|r| target.read_register(core, r));
        let at_pc = |(kind, address, _): &(BreakKind, u32, u32)| {
            *kind == BreakKind::Execute && Some(*address) == pc
        };
        let mut owners = self.breaks.iter().filter(|(k, _)| at_pc(k)).map(|(_, o)| o);
        match owners.next() {
            Some(o) if o.software && self.client.swbreak => "swbreak:;",
            Some(o) if o.hardware && self.client.hwbreak => "hwbreak:;",
            _ => "",
        }
    }

    fn report(&mut self, target: &dyn Target, stop: Stop, run: Resume, out: &mut Vec<u8>) {
        let (core, signal, details) = match stop {
            Stop::Breakpoint { core } => {
                let details = self.break_details(target, core);
                (core, SIGTRAP, details.into())
            }
            Stop::Watchpoint {
                core,
                address,
                kind,
            } => {
                let name = match kind {
                    BreakKind::Write => "watch",
                    BreakKind::Read => "rwatch",
                    BreakKind::Access | BreakKind::Execute => "awatch",
                };
                (core, SIGTRAP, format!("{name}:{address:x};"))
            }
            Stop::Stepped { core } => (core, SIGTRAP, String::new()),
            Stop::Fault { core, message } => {
                self.print(&format!("The simulation stopped: {message}\n"), out);
                (core, SIGABRT, String::new())
            }
            Stop::Limit { message } => {
                self.print(&format!("A limit was reached: {message}\n"), out);
                (self.stepped(run), SIGXCPU, String::new())
            }
        };
        self.stop(target, core, signal, details, out);
    }

    fn stop(
        &mut self,
        target: &dyn Target,
        core: usize,
        signal: u8,
        details: String,
        out: &mut Vec<u8>,
    ) {
        self.general = core;
        self.resume = core;
        let reply = stop_reply(target, core, signal, &details);
        self.cause = Some((signal, details));
        self.send(reply.as_bytes(), out);
    }
}

fn no_register(n: usize) -> TargetError {
    TargetError::invalid(format!("register number {n} does not exist here"))
}

/// The value as little-endian hex digits, or `x` digits when there is none.
fn register_text(target: &dyn Target, core: usize, n: usize) -> String {
    let value = registers::register(n)
        .flatten()
        .and_then(|r| target.read_register(core, r));
    value.map_or("xxxxxxxx".into(), |v| to_hex(&v.to_le_bytes()))
}

fn stop_reply(target: &dyn Target, core: usize, signal: u8, details: &str) -> String {
    let pc = register_text(target, core, registers::PC);
    format!(
        "T{signal:02x}{details}{:x}:{pc};thread:{:x};",
        registers::PC,
        core + 1
    )
}

/// A core number, or `None` for "any" and "all". Thread ids start at 1.
fn thread(target: &dyn Target, id: &[u8]) -> Result<Option<usize>, TargetError> {
    if matches!(id, b"-1" | b"0") {
        return Ok(None);
    }
    let n = number(id).ok_or_else(malformed)? as usize;
    match n.checked_sub(1).filter(|i| *i < target.cores()) {
        Some(i) => Ok(Some(i)),
        None => Err(TargetError::new(3, format!("no thread has the number {n}"))),
    }
}

/// Reads part of a document: `<object>:read:<name>:<offset>,<length>`.
fn transfer(target: &dyn Target, p: &[u8]) -> Reply {
    let mut parts = p.split(|b| *b == b':');
    let document = match (parts.next(), parts.next(), parts.next()) {
        (Some(b"features"), Some(b"read"), Some(b"target.xml")) => registers::target_xml(),
        (Some(b"features"), Some(b"read"), _) => {
            return Err(TargetError::new(2, "only target.xml exists"));
        }
        (Some(b"threads"), Some(b"read"), Some(b"")) => {
            let entry = |i: usize| {
                // These characters have a meaning in XML, and no use in a core name.
                let name = target.core_name(i).replace(['<', '>', '&', '"'], "_");
                format!("<thread id=\"{:x}\" name=\"{name}\"/>", i + 1)
            };
            let list: String = (0..target.cores()).map(entry).collect();
            format!("<?xml version=\"1.0\"?><threads>{list}</threads>")
        }
        _ => return text(""),
    };
    let (offset, len) = range(parts.next().ok_or_else(malformed)?)?;
    // Escapes can double the size.
    let len = (len as usize).min(MAX_PACKET / 2 - 1);
    let rest = document.as_bytes().get(offset as usize..).unwrap_or(&[]);
    let part = rest.get(..len).unwrap_or(rest);
    let mark = if part.len() < rest.len() { b'm' } else { b'l' };
    Ok(Some([&[mark], part].concat()))
}

/// Parses `address,length`. The range must fit the address space.
fn range(p: &[u8]) -> Result<(u32, u32), TargetError> {
    let (address, len) = split(p, b',').ok_or_else(malformed)?;
    let pair = number(address).zip(number(len)).ok_or_else(malformed)?;
    if u64::from(pair.0) + u64::from(pair.1) > 1 << 32 {
        return Err(TargetError::new(14, "the range passes the end of memory"));
    }
    Ok(pair)
}

/// A breakpoint and whether it was asked for as a hardware one.
type Breakpoint = ((BreakKind, u32, u32), bool);

/// Parses `type,address,kind`. `None` means a type that does not exist here.
fn breakpoint(p: &[u8]) -> Result<Option<Breakpoint>, TargetError> {
    let (kind, place) = split(p, b',').ok_or_else(malformed)?;
    let (kind, hardware) = match kind {
        b"0" => (BreakKind::Execute, false),
        b"1" => (BreakKind::Execute, true),
        b"2" => (BreakKind::Write, true),
        b"3" => (BreakKind::Read, true),
        b"4" => (BreakKind::Access, true),
        _ => return Ok(None),
    };
    // Conditions and commands would follow a semicolon. They are not offered, and `range`
    // rejects them.
    let (address, len) = range(place)?;
    let fits = match kind {
        // The size of the instruction.
        BreakKind::Execute => len == 2 || len == 4,
        _ => len > 0,
    };
    if !fits {
        return Err(TargetError::invalid(format!(
            "no breakpoint has the size {len}"
        )));
    }
    Ok(Some(((kind, address, len), hardware)))
}
