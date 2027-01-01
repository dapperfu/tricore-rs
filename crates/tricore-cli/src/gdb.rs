//! The command that lets GDB control a board.

use crate::args::{Args, Command, opt, wrong};
use crate::exit::{Outcome, Result, say, simulation, usage};
use crate::live::LIVE;
use crate::pads;
use crate::report::led_text;
use crate::session::{OUTSIDE, STIMULI, SYNTAX, Session, TARGET};
use sim_board::{Action, quantity};
use sim_mcu::{Silent, Stop as Halt};
use std::collections::BTreeSet;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::Path;
use std::time::Duration;
use tricore_debug::gdb::{BreakKind, GdbStub, Register, Resume, Status, Stop, Target, TargetError};

pub const GDB: Command = Command {
    name: "gdb",
    operands: ("FILE", 1, 1),
    about: "Wait for GDB on a port of this computer and let it control the firmware.",
    notes: SYNTAX,
    options: &[
        TARGET,
        OUTSIDE,
        STIMULI,
        LIVE,
        &[opt(
            "port",
            "N",
            "TCP port on 127.0.0.1. 0 takes a free one. Default: 1234.",
        )],
    ],
};

/// Simulated time between two looks at the connection.
const SLICE: u64 = 100_000_000;

const MONITOR: &str = "\
time                simulated time
leds                state of the LEDs
pads [PAD]          configured pads, or one pad
press BUTTON        release BUTTON
set PAD=V           drive a pad: 0, 1, z, up, down or a voltage
fault PAD=F         stuck0, stuck1, open, weak, short:GND|VDD|PAD
repair PAD          remove the fault
uart TEXT           send text to the terminal
reset               reset the chip
";

/// Purpose: Debug firmware on the board with GDB.
/// Constraints: Listens only on this computer, because the protocol has no login.
/// Requirements: None
/// Plans: 85@plans/20270101_013114_tricore-emulator-parallel-build.md
pub fn gdb(args: &Args) -> Result<Outcome> {
    let port = args.number("port")?.unwrap_or(1234);
    let port = u16::try_from(port).map_err(|_| wrong("port", &port.to_string(), "a TCP port"))?;
    if args.flag("time") {
        return Err(usage(
            "--time has no effect here: GDB decides when the run ends",
        ));
    }
    let session = Session::new(args, Path::new(&args.operands[0]))?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port));
    let listener = listener.map_err(|e| usage(format!("port {port}: {e}")))?;
    let address = listener.local_addr().map_err(simulation)?;
    say!("gdb: target remote {address}");
    let (stream, _) = listener.accept().map_err(simulation)?;
    // A second debugger is refused instead of waiting for ever.
    drop(listener);
    let mut target = Debugged {
        session,
        breaks: BTreeSet::new(),
    };
    let served = serve(stream, &mut target);
    target.session.live.finish(&target.session.board);
    served.map_err(|e| simulation(format!("gdb: {e}")))?;
    Ok(String::new().into())
}

fn serve(mut stream: TcpStream, target: &mut Debugged) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    let mut stub = GdbStub::new();
    let mut buffer = [0; 4096];
    loop {
        let running = match stub.status() {
            Status::Running => true,
            Status::Stopped => false,
            Status::Detached | Status::Killed => return Ok(()),
        };
        stream.set_nonblocking(running)?;
        let reply = match stream.read(&mut buffer) {
            Ok(0) => {
                stub.release(target);
                return Ok(());
            }
            Ok(n) => stub.receive(target, &buffer[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => stub.poll(target),
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        if !reply.is_empty() {
            stream.set_nonblocking(false)?;
            stream.set_write_timeout(Some(Duration::from_secs(10)))?;
            stream.write_all(&reply)?;
        }
    }
}

struct Debugged {
    session: Session,
    /// Watchpoints, to tell which kind was hit.
    breaks: BTreeSet<(BreakKind, u32, u32)>,
}

fn csfr_name(offset: u16) -> Option<String> {
    tricore_core::registers()
        .find(|(_, o)| *o == offset)
        .map(|(name, _)| name)
}

impl Debugged {
    fn counts(&self) -> Vec<(u32, u64)> {
        let mcu = self.session.board.mcu();
        let core = |n| (mcu.core(n).map_or(0, |c| c.regs().pc), mcu.instructions(n));
        (0..mcu.cores()).map(core).collect()
    }

    fn watchpoint(&self, core: usize, address: u32, write: bool) -> Stop {
        let mcu = self.session.board.mcu();
        let hit = self.breaks.iter().find(|(kind, start, len)| {
            let fits = match kind {
                BreakKind::Execute => false,
                BreakKind::Write => write,
                BreakKind::Read => !write,
                BreakKind::Access => true,
            };
            let offset = mcu
                .canonical(core, address)
                .wrapping_sub(mcu.canonical(core, *start));
            fits && offset < *len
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

impl Target for Debugged {
    fn cores(&self) -> usize {
        self.session.board.mcu().cores()
    }
    fn core_name(&self, core: usize) -> String {
        format!("CPU{core}")
    }

    fn read_register(&self, core: usize, register: Register) -> Option<u32> {
        let core = self.session.board.mcu().core(core)?;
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
    ) -> std::result::Result<(), TargetError> {
        let none = || TargetError::invalid("no such register");
        let core = self.session.board.mcu_mut().core_mut(core);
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
        let mcu = self.session.board.mcu();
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
    fn write_memory(
        &mut self,
        core: usize,
        address: u32,
        data: &[u8],
    ) -> std::result::Result<(), TargetError> {
        let written = self.session.board.mcu_mut().poke(core, address, data);
        let refused = || TargetError::new(14, format!("no memory to write at 0x{address:08X}"));
        written.then_some(()).ok_or_else(refused)
    }

    fn set_breakpoint(
        &mut self,
        kind: BreakKind,
        address: u32,
        len: u32,
    ) -> std::result::Result<(), TargetError> {
        if !self.breaks.insert((kind, address, len)) {
            return Ok(());
        }
        let breakpoints = self.session.board.mcu_mut().breakpoints_mut();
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
    ) -> std::result::Result<(), TargetError> {
        if !self.breaks.remove(&(kind, address, len)) {
            return Ok(());
        }
        let breakpoints = self.session.board.mcu_mut().breakpoints_mut();
        match kind {
            BreakKind::Execute => breakpoints.remove(address),
            BreakKind::Write => breakpoints.remove_watch(address, len, false, true),
            BreakKind::Read => breakpoints.remove_watch(address, len, true, false),
            BreakKind::Access => breakpoints.remove_watch(address, len, true, true),
        };
        Ok(())
    }

    fn run(
        &mut self,
        resume: Resume,
        first: bool,
    ) -> std::result::Result<Option<Stop>, TargetError> {
        let before = self.counts();
        let Session { board, live, .. } = &mut self.session;
        if first {
            // The time in front of the debugger does not count.
            live.resume(board);
        }
        let limit = board.now().after(SLICE);
        let limit = limit.map_err(|_| TargetError::invalid("the end of time is reached"))?;
        let halt = loop {
            let halt = match resume {
                Resume::Continue => board.run_until(limit, &mut Silent),
                Resume::Step(core) => board.step(core, &mut Silent),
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
        match resume {
            Resume::Continue => live.step(board),
            Resume::Step(_) => live.exchange(board),
        }
        Ok(Some(match halt {
            // An idle chip waits for the debugger or for a stimulus.
            Halt::Limit | Halt::Requested | Halt::Idle => match resume {
                Resume::Continue => return Ok(None),
                Resume::Step(core) => Stop::Stepped { core },
            },
            Halt::Breakpoint { core, .. } | Halt::Debug { core, .. } => Stop::Breakpoint { core },
            Halt::Watchpoint {
                core,
                address,
                write,
                ..
            } => self.watchpoint(core, address, write),
            Halt::Stepped => Stop::Stepped {
                core: match resume {
                    Resume::Step(core) => core,
                    Resume::Continue => 0,
                },
            },
            Halt::Unsupported { core, .. } => Stop::Fault {
                core: core.unwrap_or(0),
                message: self.session.reason(&halt),
            },
        }))
    }

    fn reset(&mut self) -> std::result::Result<(), TargetError> {
        self.session.board.reset().map_err(TargetError::invalid)
    }

    fn monitor(&mut self, _core: usize, command: &str) -> std::result::Result<String, TargetError> {
        let (name, rest) = command
            .trim()
            .split_once(' ')
            .unwrap_or((command.trim(), ""));
        let rest = rest.trim();
        let board = &mut self.session.board;
        let invalid = TargetError::invalid;
        let pair = || {
            let pair = rest.split_once('=');
            pair.ok_or_else(|| invalid(format!("{name}: expected PAD=VALUE")))
        };
        let word = || rest.to_owned();
        let action = match name {
            "help" | "" => return Ok(MONITOR.to_owned()),
            "time" => return Ok(format!("{}\n", quantity::time(board.now()))),
            "leds" => {
                let leds = board.leds().into_iter();
                let line = |l: sim_board::LedStatus| {
                    format!("{} {} ({})\n", l.name, led_text(l.state), l.net)
                };
                return Ok(leds.map(line).collect());
            }
            "pads" if rest.is_empty() => {
                return Ok(pads::table(&pads::interesting(board.pad_table()), false));
            }
            "pads" => {
                let pad = board.resolve(rest).map_err(invalid)?;
                let row = board.pad_row(&pad);
                let row = row.ok_or_else(|| invalid(format!("{pad} has no pin")))?;
                return Ok(pads::details(&row));
            }
            "press" => Action::Press(word()),
            "release" => Action::Release(word()),
            "repair" => Action::Repair(word()),
            "set" => {
                let (pad, value) = pair()?;
                Action::Set(pad.to_owned(), value.parse().map_err(invalid)?)
            }
            "fault" => {
                let (pad, value) = pair()?;
                Action::Fault(pad.to_owned(), value.parse().map_err(invalid)?)
            }
            "uart" => {
                let text = crate::session::unescape(rest);
                Action::Uart(text.ok_or_else(|| invalid("wrong escape".to_owned()))?)
            }
            _ => return Err(invalid(format!("unknown command {name}, see monitor help"))),
        };
        board.apply(&action).map_err(invalid)?;
        Ok(String::new())
    }
}
