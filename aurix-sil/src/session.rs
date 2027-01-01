//! One run of a program: the harness thread that advances the simulation, and what it shares with
//! the window.

use crate::hostcan::{self, CanBind};
use crate::machine::Machine;
use crate::record::{CalEvent, Recording, Sample};
use crate::{bus, config, dbc, frames, xcp};
use aurix_kit::Kit;
use aurix_kit::chip::{Input, Seen, Traffic};
use aurix_kit::io::{Io, States};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Virtual time between two SYNCs, in ns: the window acts on the board and samples it only there.
pub const QUANTUM: u64 = 1_000_000;

/// Seconds of samples kept for the plot, and so the longest time scale.
pub const HIST_S: f64 = 60.0;

/// Lines the CAN view keeps before it drops the oldest.
const CAN_LINES: usize = 5000;

/// Samples over which the picture averages the brightness of an LED, as the eye does.
const EYE: usize = 20;

/// Time between two looks at all pads for the IO list, which take longer than the rest of a SYNC.
const IO_EVERY: Duration = Duration::from_millis(100);

/// The board as the window sees it.
#[derive(Default)]
pub struct Board {
    pub status: String,
    /// What the CAN bus of the running board is joined to, or why it is not.
    pub can_host: Option<Result<Option<String>, String>>,
    /// Virtual time of the last SYNC, in ns.
    pub t: u64,
    /// CAN traffic in the `candump -ta` display format.
    pub can: Vec<String>,
    /// Frames not yet handed to the DBC decoder.
    pub frames: Vec<dbc::Frame>,
    /// Samples taken at each SYNC while recording.
    pub rec: Option<Recording>,
    /// The samples of the last HIST_S seconds, for the plot.
    pub hist: VecDeque<Sample>,
    /// Calibration reads and changes seen this session.
    pub cal: Vec<CalEvent>,
    /// Virtual time over wall time, measured over the last half second.
    pub speedup: f64,
    /// The IO list is open, so `io` is kept current.
    pub io_open: bool,
    /// What each pad does, for the IO list.
    pub io: States,
}

impl Board {
    /// Brightness of each LED, 0 to 1: those of the board, and those at X2.
    pub fn lights(&self) -> ([f32; 3], [f32; 6]) {
        (self.mean(|s| s.leds), self.mean(|s| s.header))
    }

    fn mean<const N: usize>(&self, leds: impl Fn(&Seen) -> [f32; N]) -> [f32; N] {
        let n = self.hist.len().min(EYE);
        let last = self.hist.iter().rev().take(n);
        let mut mean = [0.0; N];
        for sample in last {
            for (m, led) in mean.iter_mut().zip(leds(&sample.seen)) {
                *m += led / n as f32;
            }
        }
        mean
    }

    /// Takes over what the board shows at a SYNC.
    fn sync(&mut self, sample: Sample) {
        self.t = sample.t;
        if let Some(rec) = self.rec.as_mut() {
            rec.samples.push(sample);
        }
        let old = |s: &Sample| s.t + config::secs_ns(HIST_S) < sample.t;
        while self.hist.front().is_some_and(old) {
            self.hist.pop_front();
        }
        self.hist.push_back(sample);
    }

    /// Lists what happened on the CAN bus, and follows the calibrations in it.
    fn traffic(&mut self, traffic: &Traffic, snoop: &mut Option<xcp::Snoop>) {
        if self.can.len() >= CAN_LINES {
            self.can.drain(..CAN_LINES / 10);
        }
        self.can.push(frames::text(traffic));
        let Some(frame) = frames::decodable(traffic) else {
            return;
        };
        let events = snoop.as_mut().map(|s| s.feed(&frame));
        for mut e in events.into_iter().flatten() {
            e.t = self.t;
            if let Some(rec) = self.rec.as_mut() {
                rec.cal.push(e.clone());
            }
            let what = if e.write { "changed" } else { "read" };
            self.status = format!("calibration {} {what} = {}", e.name, e.value);
            self.cal.push(e);
        }
        if self.frames.len() >= CAN_LINES {
            self.frames.drain(..CAN_LINES / 10);
        }
        self.frames.push(frame);
    }
}

/// Looks at the pads for the IO list, now and then while it is open.
struct IoWatch {
    io: Io,
    last: Option<Instant>,
}

impl IoWatch {
    fn look(&mut self, board: &Mutex<Board>, machine: &Machine) {
        let open = board.lock().expect("board lock").io_open;
        if !open {
            self.last = None;
        } else if self.last.is_none_or(|l| l.elapsed() >= IO_EVERY) {
            let states = machine.io(&self.io);
            board.lock().expect("board lock").io = states;
            self.last = Some(Instant::now());
        }
    }
}

pub fn set_status(board: &Mutex<Board>, status: impl Into<String>) {
    if let Ok(mut board) = board.lock() {
        board.status = status.into();
    }
}

/// Run control for one simulation, shared by the window and the harness thread.
pub struct Ctrl {
    state: Mutex<CtrlState>,
    cv: Condvar,
    /// Inputs set in the window and not yet given to the board.
    inputs: Mutex<Vec<Input>>,
}

pub struct CtrlState {
    pub running: bool,
    /// Quanta still to run while stopped.
    pub steps: u32,
    quit: bool,
    /// Multiple of real time; ignored when `max`.
    pub speed: f64,
    pub max: bool,
    /// Bumped when the speed changes, so pacing starts over.
    pub pace: u64,
    /// Hold at the first SYNC at or after this virtual time (ns) until the window has captured it.
    pub hold_at: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Turn {
    Go,
    Hold,
    Quit,
}

impl Ctrl {
    fn new() -> Self {
        Self {
            state: Mutex::new(CtrlState {
                running: true,
                steps: 0,
                quit: false,
                speed: 1.0,
                max: false,
                pace: 0,
                hold_at: None,
            }),
            cv: Condvar::new(),
            inputs: Mutex::new(Vec::new()),
        }
    }

    /// Acts on the board from the next quantum on.
    pub fn input(&self, input: Input) {
        self.inputs.lock().expect("inputs lock").push(input);
    }

    pub fn update(&self, f: impl FnOnce(&mut CtrlState)) {
        f(&mut self.state.lock().expect("ctrl lock"));
        self.cv.notify_all();
    }

    pub fn running(&self) -> bool {
        self.state.lock().expect("ctrl lock").running
    }

    /// Ends the session at the next quantum.
    pub fn shutdown(&self) {
        self.update(|s| s.quit = true);
    }

    pub fn quitting(&self) -> bool {
        self.state.lock().expect("ctrl lock").quit
    }

    /// (speed, max, pace)
    fn pace(&self) -> (f64, bool, u64) {
        let s = self.state.lock().expect("ctrl lock");
        (s.speed, s.max, s.pace)
    }

    /// Whether the board may run one more quantum from the SYNC at virtual time `t`. Waits a
    /// moment for it, unless `poll`.
    fn turn(&self, t: u64, poll: bool) -> Turn {
        let mut state = self.state.lock().expect("ctrl lock");
        for wait in [!poll, false] {
            if state.quit {
                return Turn::Quit;
            }
            let held = state.hold_at.is_some_and(|h| t >= h);
            if !held && state.running {
                return Turn::Go;
            }
            if !held && state.steps > 0 {
                state.steps -= 1;
                return Turn::Go;
            }
            if wait {
                let moment = Duration::from_millis(100);
                state = self.cv.wait_timeout(state, moment).expect("ctrl lock").0;
            }
        }
        Turn::Hold
    }

    /// Sleeps until `due`, or until the speed changes or the session ends.
    fn sleep_until(&self, due: Instant, pace: u64) {
        let mut state = self.state.lock().expect("ctrl lock");
        while !state.quit && state.pace == pace {
            let left = due.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            state = self.cv.wait_timeout(state, left).expect("ctrl lock").0;
        }
    }
}

/// What a session simulates and what it is joined to.
pub struct Setup {
    pub kit: &'static Kit,
    pub elf: PathBuf,
    pub can: CanBind,
    /// Port of the GDB server.
    pub gdb: Option<u16>,
    pub snoop: Option<xcp::Snoop>,
    /// Where the potentiometer stands at the start.
    pub pot: u16,
}

pub struct Session {
    pub board: Arc<Mutex<Board>>,
    pub ctrl: Arc<Ctrl>,
    /// The XCP pane's way onto the CAN bus.
    pub bus: Arc<bus::Bus>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Session {
    pub fn start(setup: Setup) -> Self {
        let board = Arc::new(Mutex::new(Board {
            status: format!("starting {}", setup.elf.display()),
            ..Board::default()
        }));
        let ctrl = Arc::new(Ctrl::new());
        ctrl.input(Input::Pot(setup.pot));
        let bus = Arc::new(bus::Bus::default());
        let (b, c, x) = (Arc::clone(&board), Arc::clone(&ctrl), Arc::clone(&bus));
        let thread = Some(thread::spawn(move || {
            simulate(&b, &c, &x, setup);
            x.close();
        }));
        Self {
            board,
            ctrl,
            bus,
            thread,
        }
    }

    /// A session with nothing behind it, for a window opened with the simulation stopped.
    pub fn stopped() -> Self {
        let ctrl = Arc::new(Ctrl::new());
        ctrl.shutdown();
        let board = Board {
            status: "simulation stopped".into(),
            ..Board::default()
        };
        let bus = Arc::new(bus::Bus::default());
        bus.close();
        Self {
            board: Arc::new(Mutex::new(board)),
            ctrl,
            bus,
            thread: None,
        }
    }

    /// Ends the simulation and waits for it, so that its GDB port and CAN interface are free for
    /// the next one.
    pub fn end(&mut self) {
        self.ctrl.shutdown();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The harness thread: one simulation from start to end.
fn simulate(board: &Mutex<Board>, ctrl: &Ctrl, bus: &bus::Bus, setup: Setup) {
    // A crash of the simulator ends the session, not the window.
    let run = std::panic::AssertUnwindSafe(|| simulate_inner(board, ctrl, bus, setup));
    let crashed = |_| Err("tricore-rs crashed; the reason is on standard error".into());
    let result = std::panic::catch_unwind(run).unwrap_or_else(crashed);
    if let (Err(e), false) = (result, ctrl.quitting()) {
        eprintln!("{e}");
        set_status(board, e);
    }
    ctrl.shutdown();
}

/// Builds the simulation. A missing CAN interface is reported but does not stop it.
fn machine(board: &Mutex<Board>, setup: &Setup) -> Result<Machine, String> {
    let opened = setup.can.resolve().and_then(|name| match name {
        Some(n) => hostcan::open(&n).map(|port| Some((n, port))),
        None => Ok(None),
    });
    let (port, host) = match opened {
        Ok(Some((name, port))) => (Some(port), Ok(Some(name))),
        Ok(None) => (None, Ok(None)),
        Err(e) => {
            eprintln!("CAN is not connected to the host: {e}");
            (None, Err(e))
        }
    };
    let machine = Machine::new(setup.kit, &setup.elf, port, setup.gdb)?;
    let mut b = board.lock().expect("board lock");
    b.status = match &host {
        Ok(Some(name)) => format!("running, CAN bridged to {name}"),
        Ok(None) => "running".into(),
        Err(e) => e.clone(),
    };
    b.can_host = Some(host);
    Ok(machine)
}

fn simulate_inner(
    board: &Mutex<Board>,
    ctrl: &Ctrl,
    bus: &bus::Bus,
    mut setup: Setup,
) -> Result<(), String> {
    let mut machine = machine(board, &setup)?;
    let mut snoop = setup.snoop.take();
    let mut io = IoWatch {
        io: Io::new(setup.kit),
        last: None,
    };
    let mut origin: Option<(u64, Instant)> = None;
    let mut paced = u64::MAX;
    // (virtual ns, wall) at the start of the speed measurement.
    let mut meter: Option<(u64, Instant)> = None;
    loop {
        let t = machine.now();
        let seen = machine.seen();
        let traffic = machine.traffic();
        let note = machine.note();
        bus.give(t, &traffic);
        {
            let mut b = board.lock().expect("board lock");
            b.sync(Sample { t, seen });
            for one in &traffic {
                b.traffic(one, &mut snoop);
            }
            if let Some(n) = note {
                eprintln!("{n}");
                b.status = n;
            }
        }
        io.look(board, &machine);
        let (speed, max, pace) = ctrl.pace();
        if pace != paced {
            paced = pace;
            origin = None;
            meter = None;
        }
        // Wait for the window: stopped, or held for a capture.
        let before = Instant::now();
        let (mut waited, mut debugged) = (false, false);
        loop {
            // A debugger is waited for instead, so that it is answered at once.
            match ctrl.turn(t, debugged) {
                Turn::Quit => return Ok(()),
                Turn::Go => break,
                Turn::Hold => {
                    waited = true;
                    debugged = machine.idle()?;
                    io.look(board, &machine);
                }
            }
        }
        // Pacing starts over after a stop or a capture hold.
        if waited {
            origin = None;
        }
        if before.elapsed() > Duration::from_millis(250) {
            meter = None;
        }
        if !max {
            let start = *origin.get_or_insert((t, Instant::now()));
            let virt = t.saturating_sub(start.0) as f64 / 1e9;
            ctrl.sleep_until(start.1 + Duration::from_secs_f64(virt / speed), paced);
        }
        let m = *meter.get_or_insert((t, Instant::now()));
        let wall = m.1.elapsed().as_secs_f64();
        if wall >= 0.5 {
            board.lock().expect("board lock").speedup = t.saturating_sub(m.0) as f64 / 1e9 / wall;
            meter = Some((t, Instant::now()));
        }
        let inputs = std::mem::take(&mut *ctrl.inputs.lock().expect("inputs lock"));
        for input in inputs {
            machine.input(input)?;
        }
        for frame in bus.take() {
            machine.send(frame);
        }
        let until = (t / QUANTUM + 1) * QUANTUM;
        while !machine.run(until)? {
            // A debugger holds the CPUs; that time does not count.
            origin = None;
            meter = None;
            if ctrl.quitting() {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{KIT, free_port, program};
    use aurix_kit::chip::Seen;

    /// Power off and on at once: the GDB port must be free again.
    #[test]
    fn a_session_restarts() {
        let port = free_port();
        for _ in 0..3 {
            let mut s = Session::start(Setup {
                kit: KIT,
                elf: program("Hello_World"),
                can: CanBind::Off,
                gdb: Some(port),
                snoop: None,
                pot: 0,
            });
            let start = Instant::now();
            while s.board.lock().unwrap().t < 5 * QUANTUM {
                let status = s.board.lock().unwrap().status.clone();
                assert!(start.elapsed() < Duration::from_secs(20), "{status}");
                thread::sleep(Duration::from_millis(2));
            }
            s.end();
            assert_eq!(s.board.lock().unwrap().status, "running");
        }
    }

    #[test]
    fn a_wrong_file_is_named() {
        let mut s = Session::start(Setup {
            kit: KIT,
            elf: "missing.elf".into(),
            can: CanBind::Off,
            gdb: None,
            snoop: None,
            pot: 0,
        });
        s.thread.take().unwrap().join().unwrap();
        assert!(s.board.lock().unwrap().status.contains("missing.elf"));
        assert!(s.ctrl.quitting());
    }

    #[test]
    fn turns() {
        let c = Ctrl::new();
        assert_eq!(c.turn(0, false), Turn::Go);
        c.update(|s| s.hold_at = Some(5));
        assert_eq!((c.turn(4, true), c.turn(5, true)), (Turn::Go, Turn::Hold));
        c.update(|s| (s.hold_at, s.running, s.steps) = (None, false, 1));
        assert_eq!((c.turn(5, true), c.turn(5, true)), (Turn::Go, Turn::Hold));
        c.shutdown();
        assert_eq!(c.turn(5, false), Turn::Quit);
    }

    /// The picture shows the mean of the last samples, and the history has an end.
    #[test]
    fn brightness_and_history() {
        let mut b = Board::default();
        assert_eq!(b.lights(), ([0.0; 3], [0.0; 6]));
        for n in 0..70_000 {
            let on = if n % 2 == 0 { 1.0 } else { 0.0 };
            let leds = [1.0, on, 0.0];
            let seen = Seen {
                leds,
                header: [0.0, 0.0, 0.0, 0.0, 0.0, on],
                ..Seen::default()
            };
            b.sync(Sample {
                t: n * QUANTUM,
                seen,
            });
        }
        let ([a, half, c], [.., last]) = b.lights();
        assert!((a - 1.0).abs() < 1e-3 && (half - 0.5).abs() < 1e-3 && c == 0.0);
        assert!((last - half).abs() < 1e-3);
        assert_eq!(b.hist.len(), 60_001);
    }
}
