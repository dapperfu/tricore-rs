//! The GDB server: a debugger on a port of this computer controls the simulated CPUs while the
//! window goes on.

use aurix_kit::chip::{Chip, PS_PER_NS, ended};
use sim_board::{Action, LedState};
use sim_kernel::SimTime;
use sim_mcu::Stop as Halt;
use std::collections::BTreeSet;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::Duration;
use tricore_debug::gdb::{BreakKind, GdbStub, Register, Resume, Status, Stop, Target, TargetError};

/// How long a stopped debugger is listened to before the window gets a turn.
pub const IDLE: Duration = Duration::from_millis(20);
/// Simulated time in ps between two looks at the connection.
const SLICE: u64 = 100_000_000;

const MONITOR: &str = "\
time                simulated time
leds                state of the LEDs
press BUTTON        release BUTTON
set PAD=V           drive a pad: 0, 1, z, up, down or a voltage
reset               reset the chip
";

/// A breakpoint or watchpoint: kind, address and length.
type Breaks = BTreeSet<(BreakKind, u32, u32)>;

struct Link {
    stream: TcpStream,
    stub: GdbStub,
    breaks: Breaks,
}

/// Purpose: Debug the firmware in the window with GDB.
/// Constraints: Listens only on this computer, because the protocol has no login.
/// Requirements: None
/// Plans: 27@plans/20270101_142045_aurix-tc375-sil-gui.md
pub struct Server {
    listener: TcpListener,
    link: Option<Link>,
}

impl Server {
    pub fn open(port: u16) -> std::io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        listener.set_nonblocking(true)?;
        Ok(Self {
            listener,
            link: None,
        })
    }

    pub fn attached(&self) -> bool {
        self.link.is_some()
    }

    /// Whether a debugger holds the CPUs.
    pub fn holds(&self) -> bool {
        let stopped = |l: &Link| l.stub.status() == Status::Stopped;
        self.link.as_ref().is_some_and(stopped)
    }

    /// Takes a waiting debugger. It finds the CPUs stopped.
    pub fn accept(&mut self) {
        if self.link.is_some() {
            return;
        }
        let Ok((stream, _)) = self.listener.accept() else {
            return;
        };
        let set = stream
            .set_nodelay(true)
            .and_then(|()| stream.set_read_timeout(Some(IDLE)))
            .and_then(|()| stream.set_write_timeout(Some(Duration::from_secs(5))));
        if set.is_ok() {
            self.link = Some(Link {
                stream,
                stub: GdbStub::new(),
                breaks: Breaks::new(),
            });
        }
    }

    /// One exchange with the debugger. With `until` (ns), CPUs that run also run a slice, at most
    /// to there.
    pub fn attend(&mut self, chip: &mut Chip, until: Option<u64>) -> Result<(), String> {
        let Some(link) = &mut self.link else {
            return Ok(());
        };
        let running = link.stub.status() == Status::Running;
        let mut held = Held {
            chip,
            breaks: &mut link.breaks,
            until: until.unwrap_or(0) * PS_PER_NS,
        };
        let mut buffer = [0; 4096];
        // The next command of a stopped debugger is waited for.
        let wait = !(running && until.is_some());
        let read = link
            .stream
            .set_nonblocking(!wait)
            .and_then(|()| link.stream.read(&mut buffer));
        let quiet = |k| {
            matches!(
                k,
                ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted
            )
        };
        let mut alive = match read {
            Ok(0) => false,
            Ok(n) => {
                let reply = link.stub.receive(&mut held, &buffer[..n]);
                answer(&mut link.stream, &reply)
            }
            Err(e) => quiet(e.kind()),
        };
        if alive && until.is_some() {
            let reply = link.stub.poll(&mut held);
            alive = answer(&mut link.stream, &reply);
        }
        let status = link.stub.status();
        if !alive || matches!(status, Status::Detached | Status::Killed) {
            link.stub.release(&mut held);
            self.link = None;
        }
        match status {
            Status::Killed => Err("ended by the debugger".to_owned()),
            _ => Ok(()),
        }
    }
}

/// Whether the debugger took it.
fn answer(stream: &mut TcpStream, reply: &[u8]) -> bool {
    let sent = stream
        .set_nonblocking(false)
        .and_then(|()| stream.write_all(reply));
    sent.is_ok()
}

/// The chip in the hands of the debugger.
struct Held<'a> {
    chip: &'a mut Chip,
    /// To tell which kind of watchpoint was hit.
    breaks: &'a mut Breaks,
    /// ps
    until: u64,
}

fn csfr_name(offset: u16) -> Option<String> {
    let mut all = tricore_core::registers();
    all.find(|(_, o)| *o == offset).map(|(name, _)| name)
}

impl Held<'_> {
    /// PC and number of instructions of each CPU.
    fn counts(&self) -> Vec<(u32, u64)> {
        let mcu = self.chip.board.mcu();
        let core = |n| (mcu.core(n).map_or(0, |c| c.regs().pc), mcu.instructions(n));
        (0..mcu.cores()).map(core).collect()
    }

    fn watchpoint(&self, core: usize, address: u32, write: bool) -> Stop {
        let mcu = self.chip.board.mcu();
        let hit = self.breaks.iter().find(|(kind, start, len)| {
            let fits = match kind {
                BreakKind::Execute => false,
                BreakKind::Write => write,
                BreakKind::Read => !write,
                BreakKind::Access => true,
            };
            let start = mcu.canonical(core, *start);
            fits && mcu.canonical(core, address).wrapping_sub(start) < *len
        });
        let (kind, address) = match hit {
            // GDB compares the address with the one it asked for.
            Some((kind, start, _)) => (*kind, *start),
            None if write => (BreakKind::Write, address),
            None => (BreakKind::Read, address),
        };
        Stop::Watchpoint {
            core,
            address,
            kind,
        }
    }
}

impl Target for Held<'_> {
    fn cores(&self) -> usize {
        self.chip.board.mcu().cores()
    }
    fn core_name(&self, core: usize) -> String {
        format!("CPU{core}")
    }

    fn read_register(&self, core: usize, register: Register) -> Option<u32> {
        let core = self.chip.board.mcu().core(core)?;
        match register {
            Register::D(n) => core.regs().d.get(usize::from(n)).copied(),
            Register::A(n) => core.regs().a.get(usize::from(n)).copied(),
            Register::Csfr(offset) => core.read_csfr(offset).ok(),
        }
    }
    fn write_register(
        &mut self,
        core: usize,
        register: Register,
        value: u32,
    ) -> Result<(), TargetError> {
        let none = || TargetError::invalid("no such register");
        let core = self.chip.board.mcu_mut().core_mut(core);
        let core = core.ok_or_else(none)?;
        let regs = core.regs_mut();
        let slot = match register {
            Register::D(n) => regs.d.get_mut(usize::from(n)),
            Register::A(n) => regs.a.get_mut(usize::from(n)),
            Register::Csfr(offset) => {
                let name = csfr_name(offset).ok_or_else(none)?;
                let written = core.write_register(&name, value);
                let refused = || TargetError::invalid(format!("{name} cannot be written"));
                return written.then_some(()).ok_or_else(refused);
            }
        };
        *slot.ok_or_else(none)? = value;
        Ok(())
    }

    fn read_memory(&self, core: usize, address: u32, out: &mut [u8]) -> usize {
        let mcu = self.chip.board.mcu();
        if mcu.peek(core, address, out) {
            return out.len();
        }
        // The end of a memory lies inside. Find it byte by byte.
        let mut at = address;
        for (n, byte) in out.iter_mut().enumerate() {
            if !mcu.peek(core, at, std::slice::from_mut(byte)) {
                return n;
            }
            at = at.wrapping_add(1);
        }
        out.len()
    }
    fn write_memory(&mut self, core: usize, address: u32, data: &[u8]) -> Result<(), TargetError> {
        let written = self.chip.board.mcu_mut().poke(core, address, data);
        let refused = || TargetError::new(14, format!("no memory to write at 0x{address:08X}"));
        written.then_some(()).ok_or_else(refused)
    }

    fn set_breakpoint(
        &mut self,
        kind: BreakKind,
        address: u32,
        len: u32,
    ) -> Result<(), TargetError> {
        if !self.breaks.insert((kind, address, len)) {
            return Ok(());
        }
        let breakpoints = self.chip.board.mcu_mut().breakpoints_mut();
        match kind {
            BreakKind::Execute => {
                breakpoints.add(address);
            }
            BreakKind::Write => breakpoints.add_watch(address, len, false, true),
            BreakKind::Read => breakpoints.add_watch(address, len, true, false),
            BreakKind::Access => breakpoints.add_watch(address, len, true, true),
        }
        Ok(())
    }
    fn clear_breakpoint(
        &mut self,
        kind: BreakKind,
        address: u32,
        len: u32,
    ) -> Result<(), TargetError> {
        if !self.breaks.remove(&(kind, address, len)) {
            return Ok(());
        }
        let breakpoints = self.chip.board.mcu_mut().breakpoints_mut();
        match kind {
            BreakKind::Execute => breakpoints.remove(address),
            BreakKind::Write => breakpoints.remove_watch(address, len, false, true),
            BreakKind::Read => breakpoints.remove_watch(address, len, true, false),
            BreakKind::Access => breakpoints.remove_watch(address, len, true, true),
        };
        Ok(())
    }

    fn run(&mut self, resume: Resume, first: bool) -> Result<Option<Stop>, TargetError> {
        let before = self.counts();
        let Chip { board, lamps, .. } = &mut *self.chip;
        let now = board.now().0;
        let limit = SimTime(now.saturating_add(SLICE).min(self.until.max(now)));
        let halt = loop {
            let halt = match resume {
                Resume::Continue => board.run_until(limit, lamps),
                Resume::Step(core) => board.step(core, lamps),
            };
            let halt = halt.map_err(TargetError::invalid)?;
            // The debugger goes on from a breakpoint at the present PC.
            if let (true, Halt::Breakpoint { core, pc }) = (first, &halt)
                && before.get(*core) == Some(&(*pc, board.mcu().instructions(*core)))
            {
                continue;
            }
            break halt;
        };
        let stepped = match resume {
            Resume::Step(core) => core,
            Resume::Continue => 0,
        };
        Ok(Some(match halt {
            // An idle chip waits for the debugger or for something outside.
            Halt::Limit | Halt::Requested | Halt::Idle if resume == Resume::Continue => {
                return Ok(None);
            }
            Halt::Limit | Halt::Requested | Halt::Idle | Halt::Stepped => {
                Stop::Stepped { core: stepped }
            }
            Halt::Breakpoint { core, .. } | Halt::Debug { core, .. } => Stop::Breakpoint { core },
            Halt::Watchpoint {
                core,
                address,
                write,
                ..
            } => self.watchpoint(core, address, write),
            Halt::Unsupported { core, .. } => Stop::Fault {
                core: core.unwrap_or(0),
                message: ended(&halt),
            },
        }))
    }

    fn reset(&mut self) -> Result<(), TargetError> {
        self.chip.board.reset().map_err(TargetError::invalid)
    }

    fn monitor(&mut self, _core: usize, command: &str) -> Result<String, TargetError> {
        let command = command.trim();
        let (name, rest) = command.split_once(' ').unwrap_or((command, ""));
        let rest = rest.trim();
        let board = &mut self.chip.board;
        let action = match name {
            "help" | "" => return Ok(MONITOR.to_owned()),
            "time" => return Ok(format!("{:.6} s\n", board.now().0 as f64 / 1e12)),
            "leds" => {
                let line = |l: sim_board::LedStatus| {
                    let state = match l.state {
                        LedState::On => "on",
                        LedState::Off => "off",
                        _ => "unknown",
                    };
                    format!("{} {state} ({})\n", l.name, l.net)
                };
                return Ok(board.leds().into_iter().map(line).collect());
            }
            "press" => Action::Press(rest.to_owned()),
            "release" => Action::Release(rest.to_owned()),
            "set" => {
                let pair = rest.split_once('=');
                let (pad, value) =
                    pair.ok_or_else(|| TargetError::invalid("set: expected PAD=VALUE"))?;
                Action::Set(pad.to_owned(), value.parse().map_err(TargetError::invalid)?)
            }
            _ => {
                return Err(TargetError::invalid(format!(
                    "unknown command {name}, see monitor help"
                )));
            }
        };
        board.apply(&action).map_err(TargetError::invalid)?;
        Ok(String::new())
    }
}
