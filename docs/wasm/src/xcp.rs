//! The XCP client on `vcan0`: the connection of xcp-client to the board.

use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use xcp_a2l::transport::Link;
use xcp_a2l::Module;
use xcp_client::session::{Command, Session};
use xcp_proto::transport::{CanDriver, CanFrame, CanTransport};

use crate::sim::{Files, Machine};

/// A connection from the client to `vcan0`. While it waits for an answer, the
/// simulation runs, as nothing else in the page can do it.
struct Port {
    machine: Arc<Mutex<Machine>>,
    arrival: Duration,
}

impl CanDriver for Port {
    fn send(&mut self, frame: &CanFrame) -> io::Result<()> {
        let mut m = self.machine.lock().unwrap();
        m.send_data(frame.id, frame.extended, &frame.data).map_err(io::Error::other)
    }

    fn recv(&mut self, timeout: Duration) -> io::Result<Option<CanFrame>> {
        let mut m = self.machine.lock().unwrap();
        let end = Duration::from_nanos(m.now()) + timeout;
        loop {
            if let Some(f) = m.vcan.received() {
                self.arrival = Duration::from_nanos(f.t);
                return Ok(Some(CanFrame { id: f.id, extended: f.extended, data: f.data }));
            }
            if Duration::from_nanos(m.now()) >= end {
                return Ok(None);
            }
            m.run_ahead().map_err(io::Error::other)?;
        }
    }

    fn now(&self) -> Duration {
        Duration::from_nanos(self.machine.lock().unwrap().now())
    }

    fn arrival(&self) -> Duration {
        self.arrival
    }
}

/// A session for the board, described by `module` from the file `name`.
pub fn session(machine: &Arc<Mutex<Machine>>, name: &str, module: Module) -> Session {
    let machine = Arc::clone(machine);
    let mut s = Session::in_step(Box::new(move |_, _, opts| {
        machine.lock().unwrap().vcan.listen();
        Ok(Box::new(CanTransport {
            driver: Port { machine: Arc::clone(&machine), arrival: Duration::ZERO },
            tx_id: opts.cto_id,
            rx_id: opts.dto_id,
            extended: opts.extended,
            pad: true,
        }))
    }));
    s.kind = "CAN".into();
    s.target = "vcan0, the CAN bus in this page".into();
    describe(&mut s, name, module);
    s
}

/// Takes the description of the server from `module`.
pub fn describe(s: &mut Session, name: &str, module: Module) {
    let _ = s.tx.send(Command::Lost);
    s.step();
    for t in &module.transports {
        if let Link::Can { cro_id, dto_id, extended } = t.link {
            s.cto_id = format!("0x{cro_id:X}");
            s.dto_id = format!("0x{dto_id:X}");
            s.extended = extended;
            break;
        }
    }
    s.set_module(PathBuf::from(name), module);
}

/// The variables of a program in the page. Its ELF file has no debug information, so they are in
/// its A2L file.
pub fn module_of_program(files: &Files) -> (Module, Vec<String>) {
    let none = || xcp_a2l::module_from_symbols("none", &[]);
    match files.a2l.map(|a| Module::parse(&String::from_utf8_lossy(a))) {
        Some(Ok(m)) => (m, vec![]),
        Some(Err(e)) => (none(), vec![e.to_string()]),
        None => (none(), vec![]),
    }
}

/// The variables in an ELF file, and what the reader could not find out.
pub fn module_of(name: &str, elf: &[u8]) -> (Module, Vec<String>) {
    match xcp_a2l::generate_from_elf(name.trim_end_matches(".elf"), elf) {
        Ok(g) => (g.module, g.warnings),
        // The client takes its own demo server's variables if it has none.
        Err(e) => (xcp_a2l::module_from_symbols("none", &[]), vec![e]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{BOARDS, PROGRAMS};
    use aurix_kit::{Kit, TC334, TC375};
    use xcp_client::session::ConnectOpts;

    fn connect(kit: &'static Kit, program: &str) -> (Arc<Mutex<Machine>>, Session) {
        let p = PROGRAMS.iter().find(|p| p.name == program).unwrap();
        let mut m = Machine::new();
        m.kit = kit;
        let files = p.files(kit);
        m.load(p.name, files.elf.to_vec());
        for _ in 0..50 {
            m.step();
        }
        let m = Arc::new(Mutex::new(m));
        let (module, _) = module_of_program(files);
        let mut s = session(&m, p.name, module.clone());
        let opts: ConnectOpts = s.opts().unwrap();
        let _ = s.tx.send(Command::Connect { kind: s.kind.clone(), target: String::new(), module: Box::new(module), opts });
        s.step();
        assert!(s.connected(), "{program}: {:?}", s.shared.lock().unwrap().log);
        (m, s)
    }

    fn run(m: &Arc<Mutex<Machine>>, s: &mut Session, ms: u32) {
        for _ in 0..ms {
            m.lock().unwrap().step();
            s.step();
        }
    }

    fn calibration(s: &Session, name: &str) -> (usize, Option<f64>) {
        let g = s.shared.lock().unwrap();
        let i = g.module.as_ref().unwrap().characteristics.iter().position(|c| c.name == name).unwrap();
        (i, g.cal_read[i])
    }

    #[test]
    fn calibrations_of_the_programs_are_read() {
        for p in PROGRAMS.iter().filter(|p| p.xcp()) {
            for kit in BOARDS {
                let (_, s) = connect(kit, p.name);
                let g = s.shared.lock().unwrap();
                assert!(!g.cal_read.is_empty(), "{}", p.name);
                assert!(g.cal_read.iter().all(Option::is_some), "{}: {:?}", p.name, g.log);
            }
        }
    }

    #[test]
    fn a_calibration_changes_what_the_board_does() {
        BOARDS.into_iter().for_each(calibrate);
    }

    fn calibrate(kit: &'static Kit) {
        let (m, mut s) = connect(kit, "Full_Board_Demo");
        m.lock().unwrap().set_pot(4095);
        run(&m, &mut s, 100);
        assert!(m.lock().unwrap().lights[0] > 0.95);
        let write = |s: &Session, name: &str, text: &str| {
            let _ = s.tx.send(Command::Write { index: calibration(s, name).0, text: text.into() });
        };
        write(&s, "led1Request", "250");
        write(&s, "led1Manual", "1");
        run(&m, &mut s, 200);
        assert_eq!(calibration(&s, "led1Manual").1, Some(1.0));
        let lit = m.lock().unwrap().lights[0];
        assert!((lit - 0.25).abs() < 0.05, "{lit}");
    }

    #[test]
    fn an_led_at_x2_follows_its_calibrations() {
        for kit in BOARDS {
            let (m, mut s) = connect(kit, "Blink6");
            let set = |s: &Session, name: &str, text: &str| {
                let _ = s.tx.send(Command::Write { index: calibration(s, name).0, text: text.into() });
            };
            set(&s, "X2_38_duty_pct", "100");
            run(&m, &mut s, 100);
            assert!(m.lock().unwrap().header[5] > 0.95);
            set(&s, "X2_38_enabled", "0");
            run(&m, &mut s, 100);
            assert!(m.lock().unwrap().header[5] < 0.05);
        }
    }

    #[test]
    fn each_system_stops_blinking_over_xcp() {
        for p in PROGRAMS.iter().filter(|p| p.short() == "SimpleXCPBlink") {
            for kit in BOARDS {
                let (m, mut s) = connect(kit, p.name);
                assert!(m.lock().unwrap().lights[0] > 0.95, "{}", p.name);
                let index = calibration(&s, "ledEnabled").0;
                let _ = s.tx.send(Command::Write { index, text: "0".into() });
                run(&m, &mut s, 600);
                for _ in 0..11 {
                    assert!(m.lock().unwrap().lights[0] < 0.05, "{}", p.name);
                    run(&m, &mut s, 100);
                }
            }
        }
    }

    #[test]
    fn the_button_needs_its_flag_in_each_system() {
        for p in PROGRAMS.iter().filter(|p| p.short() == "SwitchPwmXCP") {
            for kit in BOARDS {
                let (m, mut s) = connect(kit, p.name);
                for (flag, lit) in [("0", false), ("1", true)] {
                    let index = calibration(&s, "led1Enabled").0;
                    let _ = s.tx.send(Command::Write { index, text: flag.into() });
                    run(&m, &mut s, 100);
                    m.lock().unwrap().set_switch(0, true);
                    run(&m, &mut s, 50);
                    m.lock().unwrap().set_switch(0, false);
                    run(&m, &mut s, 50);
                    assert_eq!(m.lock().unwrap().lights[0] > 0.5, lit, "{}", p.name);
                }
            }
        }
    }

    /// What About Demo says of Full_Board_Demo: RESET keeps the EEPROM, Reset makes a new one.
    #[test]
    fn stored_settings_survive_the_reset_button() {
        let (m, mut s) = connect(&TC375, "Full_Board_Demo");
        m.lock().unwrap().set_pot(4095);
        for (name, text) in [("led1Request", "250"), ("led1Manual", "1"), ("storeRequest", "1")] {
            let _ = s.tx.send(Command::Write { index: calibration(&s, name).0, text: text.into() });
        }
        run(&m, &mut s, 500);
        let _ = s.tx.send(Command::Lost);
        m.lock().unwrap().set_switch(1, true);
        run(&m, &mut s, 20);
        m.lock().unwrap().set_switch(1, false);
        run(&m, &mut s, 300);
        let lit = m.lock().unwrap().lights[0];
        assert!((lit - 0.25).abs() < 0.05, "{lit}");
        m.lock().unwrap().reset();
        run(&m, &mut s, 300);
        assert!(m.lock().unwrap().lights[0] > 0.95);
    }

    #[test]
    fn measurements_arrive_with_virtual_time() {
        let (m, mut s) = connect(&TC334, "Buttons_Pot_CAN");
        let _ = s.tx.send(Command::Start { selected: vec![0, 1, 2] });
        run(&m, &mut s, 1000);
        let g = s.shared.lock().unwrap();
        assert!(g.daq_running, "{:?}", g.log);
        let points = &g.samples[&0];
        let span = points.last().unwrap()[0] - points[0][0];
        assert!(points.len() > 5 && (0.8..1.01).contains(&span), "{} in {span} s", points.len());
        assert!(points.windows(2).all(|p| p[0][0] < p[1][0]));
    }

    #[test]
    fn a_stopped_or_silent_board_gives_an_error_soon() {
        let (m, mut s) = connect(&TC334, "LED_Blink_XCP");
        m.lock().unwrap().running = false;
        let _ = s.tx.send(Command::Status);
        s.step();
        let log = s.shared.lock().unwrap().log.last().cloned().unwrap();
        assert!(log.contains("stopped"), "{log}");
        // Nobody answers on this identifier.
        m.lock().unwrap().running = true;
        s.cto_id = "0x123".into();
        let opts = s.opts().unwrap();
        let module = s.shared.lock().unwrap().module.clone().unwrap();
        let _ = s.tx.send(Command::Lost);
        let _ = s.tx.send(Command::Connect { kind: "CAN".into(), target: String::new(), module: Box::new(module), opts });
        let t = m.lock().unwrap().now();
        s.step();
        assert!(!s.connected());
        assert!(m.lock().unwrap().now() - t < 1_200_000_000);
    }

    #[test]
    fn a_file_without_variables_gives_none() {
        let (module, warnings) = module_of("x.elf", b"not an elf");
        assert!(module.measurements.is_empty() && module.characteristics.is_empty() && !warnings.is_empty());
    }
}
