//! The board with its connections: a CAN interface of the host and a debugger. The harness thread
//! in session.rs advances it in quanta of 1 ms.

use crate::{gdb, hostcan};
use aurix_kit::Kit;
use aurix_kit::chip::{Chip, Input, OUTSIDE, Seen, Traffic};
use aurix_kit::io::{Io, States};
use sim_board::{CAN_NETWORK, CanFrame};
use sim_native::{CanBridge, SocketCan};
use std::path::Path;

pub struct Machine {
    chip: Chip,
    can: Option<CanBridge<SocketCan>>,
    /// Bridge problems at which the next note is due.
    can_due: u64,
    gdb: Option<gdb::Server>,
    note: Option<String>,
}

impl Machine {
    /// Loads the ELF. `can` is an interface of the host. A debugger can connect to the port `gdb`
    /// on 127.0.0.1 at any time.
    pub fn new(
        kit: &Kit,
        elf: &Path,
        can: Option<SocketCan>,
        gdb: Option<u16>,
    ) -> Result<Self, String> {
        let name = elf.display();
        let bytes = std::fs::read(elf).map_err(|e| format!("{name}: {e}"))?;
        let mut chip = Chip::new(kit, &bytes).map_err(|e| format!("{name}: {e}"))?;
        let can = match can {
            Some(port) => {
                let bridge = CanBridge::new(&mut chip.board, CAN_NETWORK, OUTSIDE, port, None);
                Some(bridge?)
            }
            None => {
                chip.board.join_can(Some(CAN_NETWORK), OUTSIDE)?;
                None
            }
        };
        let open = |port| {
            let server = gdb::Server::open(port);
            server.map_err(|e| format!("GDB server on port {port}: {e}"))
        };
        Ok(Self {
            chip,
            can,
            can_due: 1,
            gdb: gdb.map(open).transpose()?,
            note: None,
        })
    }

    /// Virtual time in ns.
    pub fn now(&self) -> u64 {
        self.chip.now()
    }

    /// Advances to `until` (ns). False if it is not there yet because a debugger holds the CPUs.
    /// An error if the simulation has ended.
    pub fn run(&mut self, until: u64) -> Result<bool, String> {
        self.chip.settle()?;
        if let Some(can) = &mut self.can {
            can.pump(&mut self.chip.board);
        }
        if let Some(gdb) = &mut self.gdb {
            gdb.accept();
            while gdb.attached() && self.chip.now() < until {
                gdb.attend(&mut self.chip, Some(until))?;
                if gdb.holds() {
                    return Ok(false);
                }
            }
        }
        self.chip.run(until)?;
        Ok(true)
    }

    /// Answers a debugger while the window holds the simulation. False if there is none.
    pub fn idle(&mut self) -> Result<bool, String> {
        let Some(gdb) = &mut self.gdb else {
            return Ok(false);
        };
        gdb.accept();
        gdb.attend(&mut self.chip, None)?;
        Ok(gdb.attached())
    }

    pub fn input(&mut self, input: Input) -> Result<(), String> {
        self.chip.input(input)
    }

    pub fn seen(&mut self) -> Seen {
        self.chip.seen()
    }

    /// What has happened on the CAN bus since the last call.
    pub fn traffic(&mut self) -> Vec<Traffic> {
        self.chip.traffic()
    }

    /// Puts a frame from outside on the CAN bus. One that the bus refuses does not end the run.
    pub fn send(&mut self, frame: CanFrame) {
        if let Err(e) = self.chip.send(frame) {
            self.note = Some(format!("CAN: {e}"));
        }
    }

    pub fn io(&self, io: &Io) -> States {
        io.states(&self.chip.board)
    }

    /// Something the user should know, once.
    pub fn note(&mut self) -> Option<String> {
        if let Some(stats) = self.can.as_ref().map(CanBridge::stats)
            && stats.problems() >= self.can_due
        {
            let problems = stats.problems();
            // Doubles, so that a dead interface does not fill the status line.
            self.can_due = problems * 2;
            let last = stats.last_problem.as_deref();
            return Some(format!(
                "CAN {}: {problems} problems, last: {}",
                hostcan::KIND,
                last.unwrap_or("frames came too fast")
            ));
        }
        self.note.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::QUANTUM;
    use crate::tests::{KIT, program};
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::{Duration, Instant};

    /// The demo blinks.
    #[test]
    fn hello_world_blinks() {
        let mut m = Machine::new(KIT, &program("Hello_World"), None, None).unwrap();
        m.input(Input::Pot(2048)).unwrap();
        let mut changes = 0;
        let mut last = m.seen().leds;
        for n in 1..=2500 {
            assert!(m.run(n * QUANTUM).unwrap());
            assert_eq!(m.now(), n * QUANTUM);
            let now = m.seen().leds;
            changes += usize::from(now.map(|l| l > 0.5) != last.map(|l| l > 0.5));
            last = now;
        }
        assert!(changes >= 2, "{changes}");
    }

    fn packet(text: &str) -> Vec<u8> {
        let sum = text.bytes().fold(0u8, u8::wrapping_add);
        format!("${text}#{sum:02x}").into_bytes()
    }

    /// GDB finds the CPUs stopped, lets them run, and stops them. Without it they go on.
    #[test]
    fn a_debugger_holds_and_releases() {
        let port = crate::tests::free_port();
        let mut m = Machine::new(KIT, &program("Hello_World"), None, Some(port)).unwrap();
        assert!(m.run(QUANTUM).unwrap());
        let mut gdb = TcpStream::connect(("127.0.0.1", port)).unwrap();
        gdb.set_nonblocking(true).unwrap();
        let held = |m: &mut Machine| {
            let start = Instant::now();
            while m.run(m.now() + QUANTUM).unwrap() {
                assert!(start.elapsed() < Duration::from_secs(20));
            }
        };
        held(&mut m);
        let t = m.now();
        // While the window is stopped it answers too.
        gdb.write_all(&packet("?")).unwrap();
        let (mut got, start) = (String::new(), Instant::now());
        while !got.contains("#") {
            assert!(m.idle().unwrap() && start.elapsed() < Duration::from_secs(5));
            let mut buffer = [0; 256];
            let n = gdb.read(&mut buffer).unwrap_or(0);
            got += &String::from_utf8_lossy(&buffer[..n]);
        }
        assert!(got.contains("$T05") || got.contains("$S05"), "{got}");
        assert_eq!(m.now(), t);

        gdb.write_all(b"+").unwrap();
        gdb.write_all(&packet("c")).unwrap();
        let start = Instant::now();
        while m.now() < t + 5 * QUANTUM {
            m.run(m.now() + QUANTUM).unwrap();
            assert!(start.elapsed() < Duration::from_secs(20));
        }
        gdb.write_all(&[3]).unwrap();
        held(&mut m);
        drop(gdb);
        let t = m.now();
        let start = Instant::now();
        while m.now() < t + 5 * QUANTUM {
            m.run(m.now() + QUANTUM).unwrap();
            assert!(start.elapsed() < Duration::from_secs(20));
        }
    }
}
