//! The simulation behind the page: the board, its inputs and `vcan0`.

use aurix_kit::io::{Io, States};
use aurix_kit::{Kit, TC334, TC375};
use aurix_kit::chip::{BUTTONS, Chip, HEADER_LEDS, Input, LEDS, OUTSIDE};
use sim_board::CAN_NETWORK;

use crate::vcan::{Vcan, data_frame, parse};

/// Virtual time (ns) between two looks at the host clock: short enough that a slow program does
/// not hold up the page.
const SLICE: u64 = 200_000;
/// One press of Step. LEDs are measured over at least as long, which is one period of their PWM.
const STEP: u64 = 1_000_000;

/// Purpose: The operating system of a program, by which the list of programs is sorted.
/// Requirements: None
/// Plans: 15@plans/20270101_190325_demo-list-by-rtos.md
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum System {
    Bare,
    FreeRtos,
    ChibiOs,
    Trampoline,
}

impl System {
    /// In the order of the list.
    pub const ALL: [Self; 4] = [Self::Bare, Self::FreeRtos, Self::ChibiOs, Self::Trampoline];

    pub fn title(self) -> &'static str {
        match self {
            Self::Bare => "No RTOS",
            Self::FreeRtos => "FreeRTOS",
            Self::ChibiOs => "ChibiOS",
            Self::Trampoline => "Trampoline",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Bare => "A loop and interrupts on each CPU, with the drivers of iLLD alone",
            Self::FreeRtos => "Tasks with priorities, each with a loop that waits",
            Self::ChibiOs => "Threads with priorities. The smallest step from one to another",
            Self::Trampoline => "OSEK/VDX: tasks, alarms and resources come from a configuration file",
        }
    }

    pub fn programs(self) -> impl Iterator<Item = &'static Program> {
        PROGRAMS.iter().filter(move |p| p.system == self)
    }
}

/// A program in the page. The same source makes a file for each board.
pub struct Program {
    pub system: System,
    /// With the system at the end, if it has one.
    pub name: &'static str,
    /// In the order of `BOARDS`.
    files: [Files; BOARDS.len()],
    pub about: &'static str,
}

pub struct Files {
    pub elf: &'static [u8],
    /// Its CAN database.
    pub dbc: Option<&'static [u8]>,
    /// The variables for its XCP server, if it has one.
    pub a2l: Option<&'static [u8]>,
}

/// The boards in the page, the first at the start.
pub const BOARDS: [&Kit; 2] = [&TC375, &TC334];

impl Program {
    pub fn files(&self, kit: &Kit) -> &Files {
        let i = BOARDS.iter().position(|b| *b == kit);
        &self.files[i.expect("a board of the page")]
    }

    /// The name without the system, for the list.
    pub fn short(&self) -> &'static str {
        self.name.strip_suffix(self.system.title()).map_or(self.name, |n| n.trim_end_matches('_'))
    }

    pub fn xcp(&self) -> bool {
        self.files.iter().any(|f| f.a2l.is_some())
    }
}

/// The files of the program that the page starts with.
pub fn first(kit: &Kit) -> &'static Files {
    PROGRAMS[0].files(kit)
}

/// A program of the page by its name.
pub fn program(name: &str) -> Option<&'static Program> {
    PROGRAMS.iter().find(|p| p.name == name)
}

/// Whether the XCP client has something to talk to in the program `name`. A
/// file of the user's own may have a server, so it counts as one that has.
pub fn has_xcp(name: &str) -> bool {
    program(name).is_none_or(Program::xcp)
}

/// How the list of programs shows `name`: with a mark if it is one of
/// [`PROGRAMS`] with an XCP server. Links have the name alone.
pub fn label(name: &str) -> String {
    let marked = program(name).is_some_and(Program::xcp);
    if marked { format!("{name} [xcp]") } else { name.into() }
}

macro_rules! file {
    ($board:literal, $name:literal, $kind:literal) => {
        include_bytes!(concat!("../programs/", $board, "/", $name, $kind))
    };
}

macro_rules! files {
    ($board:literal, $name:literal) => {
        Files {
            elf: file!($board, $name, ".elf"),
            dbc: Some(file!($board, $name, ".dbc")),
            a2l: Some(file!($board, $name, ".a2l")),
        }
    };
}

macro_rules! program {
    ($system:ident, $name:literal, $about:literal) => {
        Program {
            system: System::$system,
            name: $name,
            files: [files!("TC375", $name), files!("TC334", $name)],
            about: $about,
        }
    };
}

/// Purpose: The programs in the page.
/// Rationale: Each shows something on the LEDs without wires or a serial port, has XCP or a DBC
/// file, and was written for this project.
/// Requirements: None
/// Plans: 17@plans/20270101_170748_web-sil.md
/// Plans: 42@plans/20270101_180222_tc334-lite-kit-sil.md
/// Plans: 40@plans/20270101_183709_blink6-header-leds-xcp.md
/// Plans: 42@plans/20270101_190325_demo-list-by-rtos.md
pub const PROGRAMS: [Program; 10] = [
    program!(
        Bare,
        "Full_Board_Demo",
        "All CPUs, both LEDs, POT, BUTTON1, temperature, and the EEPROM of the TC375. DBC, XCP: five calibrations"
    ),
    program!(
        Bare,
        "Blink6",
        "Six LEDs at connector X2 count in binary. DBC, XCP: 18 calibrations set which blink, how fast and how long"
    ),
    program!(
        Bare,
        "Buttons_Pot_CAN",
        "POT dims LED1, BUTTON1 switches LED2, a CAN frame reports them. DBC, XCP: one calibration"
    ),
    program!(
        Bare,
        "LED_Blink_XCP",
        "The LEDs blink, and three waves go out on CAN. DBC, XCP calibrations set each rate"
    ),
    program!(
        FreeRtos,
        "SimpleXCPBlink_FreeRTOS",
        "LED1 blinks from a task with a loop. DBC, XCP: one calibration switches it off"
    ),
    program!(
        FreeRtos,
        "SwitchPwmXCP_FreeRTOS",
        "BUTTON1 switches LED1, six LEDs at X2 have a brightness each, a CAN frame has the inputs. DBC, XCP: 13 calibrations"
    ),
    program!(
        ChibiOs,
        "SimpleXCPBlink_ChibiOS",
        "LED1 blinks from a thread with a loop. DBC, XCP: one calibration switches it off"
    ),
    program!(
        ChibiOs,
        "SwitchPwmXCP_ChibiOS",
        "BUTTON1 switches LED1, six LEDs at X2 have a brightness each, a CAN frame has the inputs. DBC, XCP: 13 calibrations"
    ),
    program!(
        Trampoline,
        "SimpleXCPBlink_Trampoline",
        "LED1 blinks from a task that an alarm activates. DBC, XCP: one calibration switches it off"
    ),
    program!(
        Trampoline,
        "SwitchPwmXCP_Trampoline",
        "BUTTON1 switches LED1, six LEDs at X2 have a brightness each, a CAN frame has the inputs. DBC, XCP: 13 calibrations"
    ),
];

pub struct Machine {
    /// The board on which the program runs.
    pub kit: &'static Kit,
    pub name: String,
    elf: Vec<u8>,
    chip: Option<Chip>,
    pub running: bool,
    pub status: String,
    /// Share of the time in which LED1 to LED3 are lit, 0 to 1.
    pub lights: [f32; LEDS.len()],
    /// The same for the LEDs at X2.
    pub header: [f32; HEADER_LEDS.len()],
    /// Virtual time (ns) of `lights`.
    looked: u64,
    /// BUTTON1 and RESET.
    pub switches: [bool; BUTTONS.len()],
    /// RESET was pressed, which the XCP client has to know.
    pub restarted: bool,
    pub pot: u16,
    pub vcan: Vcan,
    /// Virtual time that the host clock is ahead, in ns.
    debt: u64,
    /// Virtual time that already ran while the XCP client waited, in ns.
    ahead: u64,
}

impl Machine {
    pub fn new() -> Self {
        let mut m = Self {
            kit: BOARDS[0],
            name: String::new(),
            elf: Vec::new(),
            chip: None,
            running: false,
            status: String::new(),
            lights: Default::default(),
            header: Default::default(),
            looked: 0,
            switches: Default::default(),
            restarted: false,
            pot: 2048,
            vcan: Vcan::default(),
            debt: 0,
            ahead: 0,
        };
        m.load(PROGRAMS[0].name, first(m.kit).elf.to_vec());
        m
    }

    /// Loads a program and runs it from reset.
    pub fn load(&mut self, name: &str, elf: Vec<u8>) {
        self.name = name.into();
        self.elf = elf;
        self.running = true;
        self.reset();
    }

    /// Power-on reset. The inputs stay as they are, and so do the frames
    /// that the page repeats.
    pub fn reset(&mut self) {
        self.vcan.restart();
        self.lights = Default::default();
        self.header = Default::default();
        self.looked = 0;
        self.debt = 0;
        self.ahead = 0;
        self.chip = None;
        let chip = Chip::new(self.kit, &self.elf).and_then(|mut c| c.board.join_can(Some(CAN_NETWORK), OUTSIDE).map(|()| c));
        match chip {
            Ok(chip) => {
                self.chip = Some(chip);
                self.status = if self.running { "running" } else { "stopped" }.into();
                for i in 0..BUTTONS.len() {
                    // One that is up is so already.
                    if self.switches[i] {
                        self.set_switch(i, true);
                    }
                }
                self.set_pot(self.pot);
            }
            Err(e) => {
                self.running = false;
                self.status = format!("{}: {e}", self.name);
            }
        }
    }

    /// Runs the loaded file from reset on another board. Returns false if it is the same board.
    pub fn change_board(&mut self, kit: &'static Kit) -> bool {
        let change = self.kit != kit;
        if change {
            self.kit = kit;
            self.running = true;
            self.reset();
        }
        change
    }

    /// What each pad does now.
    pub fn io(&self, io: &Io) -> States {
        self.chip.as_ref().map_or_else(States::new, |c| io.states(&c.board))
    }

    pub fn loaded(&self) -> bool {
        self.chip.is_some()
    }

    /// Virtual time in ns.
    pub fn now(&self) -> u64 {
        self.chip.as_ref().map_or(0, Chip::now)
    }

    /// Does something with the board, and stops at an error.
    fn with(&mut self, f: impl FnOnce(&mut Chip, &mut Vcan) -> Result<(), String>) -> bool {
        let Some(chip) = &mut self.chip else {
            return false;
        };
        let done = f(chip, &mut self.vcan);
        if let Err(e) = &done {
            self.running = false;
            self.status = e.clone();
        }
        done.is_ok()
    }

    /// A click that is over at once still presses the button for a while, see chip.rs.
    pub fn set_switch(&mut self, i: usize, on: bool) {
        self.switches[i] = on;
        self.restarted |= on && BUTTONS[i] == "RESET";
        self.with(|c, _| c.input(Input::Button(i, on)));
    }

    pub fn set_pot(&mut self, value: u16) {
        self.pot = value;
        self.with(|c, _| c.input(Input::Pot(value)));
    }

    /// Sends one frame from the page.
    pub fn send(&mut self, text: &str) -> Result<(), String> {
        match &mut self.chip {
            Some(chip) => self.vcan.send(chip, parse(text)?),
            None => Err("no program is loaded".into()),
        }
    }

    /// Sends the frame of a program in the page.
    pub fn send_data(&mut self, id: u32, extended: bool, data: &[u8]) -> Result<(), String> {
        self.moving()?;
        match &mut self.chip {
            Some(chip) => self.vcan.send(chip, data_frame(id, extended, data)?),
            None => Err("no program is loaded".into()),
        }
    }

    fn moving(&self) -> Result<(), String> {
        if self.running { Ok(()) } else { Err("the simulation is stopped".into()) }
    }

    /// Runs on for a program in the page that waits for a frame. The time is
    /// taken off the next [`Self::tick`].
    pub fn run_ahead(&mut self) -> Result<(), String> {
        self.moving()?;
        self.ahead += SLICE;
        if self.advance() { Ok(()) } else { Err(self.status.clone()) }
    }

    /// Runs for one slice.
    fn advance(&mut self) -> bool {
        self.with(|c, v| {
            c.settle()?;
            v.schedule(c);
            let ran = c.run(c.now() + SLICE);
            v.collect(c);
            ran
        })
    }

    fn look(&mut self) {
        let now = self.now();
        if let Some(chip) = self.chip.as_mut().filter(|_| now >= self.looked + STEP) {
            let seen = chip.seen();
            (self.lights, self.header) = (seen.leds, seen.header);
            self.looked = now;
        }
    }

    pub fn step(&mut self) {
        for _ in 0..STEP / SLICE {
            if !self.advance() {
                break;
            }
        }
        self.look();
    }

    /// Runs for `wall` seconds of host time at `speed` times real time, or as
    /// far as it gets with None, until `expired` says that the page needs its turn.
    pub fn tick(&mut self, wall: f64, speed: Option<f64>, expired: impl Fn() -> bool) {
        if !self.running {
            self.debt = 0;
            self.ahead = 0;
            return;
        }
        let start = self.now();
        let end = match speed {
            Some(s) => {
                let due = self.debt + (wall * s * 1e9) as u64;
                let done = due.min(self.ahead);
                self.ahead -= done;
                start + due - done
            }
            None => u64::MAX,
        };
        while self.now() + SLICE <= end {
            if !self.advance() {
                break;
            }
            if expired() {
                break;
            }
        }
        // What is left is made up for later, unless the host is too slow for it.
        self.debt = if speed.is_some() { (end - self.now()).min(SLICE) } else { 0 };
        self.look();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dbc::Dbc;

    fn run(m: &mut Machine, ms: u64) {
        let end = m.now() + ms * STEP;
        while m.now() < end {
            m.step();
            assert!(m.loaded() && m.status == "running", "{}: {}", m.name, m.status);
        }
    }

    fn on(kit: &'static Kit, name: &str) -> Machine {
        let files = program(name).unwrap().files(kit);
        let mut m = Machine::new();
        m.kit = kit;
        m.load(name, files.elf.to_vec());
        m.vcan.dbc = files.dbc.map(|d| Dbc::parse(name, d).unwrap());
        m
    }

    /// The program on each board.
    fn each(name: &str) -> impl Iterator<Item = Machine> {
        BOARDS.into_iter().map(move |kit| on(kit, name))
    }

    /// How often LED1 and LED2 change in `ms` milliseconds.
    fn changes(m: &mut Machine, ms: u64) -> [usize; 2] {
        let mut count = [0; 2];
        for _ in 0..ms {
            let before = m.lights;
            run(m, 1);
            for i in 0..2 {
                count[i] += usize::from((before[i] > 0.5) != (m.lights[i] > 0.5));
            }
        }
        count
    }

    #[test]
    fn every_program_runs() {
        for p in &PROGRAMS {
            each(p.name).for_each(|mut m| run(&mut m, 100));
        }
    }

    #[test]
    fn each_system_blinks_led1() {
        for system in &System::ALL[1..] {
            assert!(system.programs().count() > 0);
            for mut m in each(&format!("SimpleXCPBlink_{}", system.title())) {
                run(&mut m, 250);
                assert_eq!(changes(&mut m, 2000), [4, 0], "{}", m.name);
            }
        }
    }

    #[test]
    fn each_system_dims_six_leds_and_follows_the_button() {
        for system in &System::ALL[1..] {
            for mut m in each(&format!("SwitchPwmXCP_{}", system.title())) {
                run(&mut m, 100);
                for (lit, duty) in m.header.iter().zip([1.0, 0.5, 0.25, 0.125, 0.0625, 0.03125]) {
                    assert!((lit - duty).abs() < 0.01, "{}: {:?}", m.name, m.header);
                }
                for on in [true, false] {
                    m.set_switch(0, true);
                    run(&mut m, 50);
                    m.set_switch(0, false);
                    run(&mut m, 50);
                    assert_eq!(m.lights[0] > 0.5, on, "{}", m.name);
                }
            }
        }
    }

    #[test]
    fn blink6_counts_at_x2() {
        for mut m in each("Blink6") {
            run(&mut m, 3250);
            assert_eq!(m.header, [0.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
        }
    }

    #[test]
    fn every_program_has_a_bus_and_a_line_in_the_list() {
        assert_eq!(System::ALL.into_iter().flat_map(System::programs).count(), PROGRAMS.len());
        for p in &PROGRAMS {
            for f in &p.files {
                assert!(f.dbc.is_some() || f.a2l.is_some(), "{}", p.name);
            }
        }
        let short = |name| program(name).unwrap().short();
        assert_eq!(short("SimpleXCPBlink_ChibiOS"), "SimpleXCPBlink");
        assert_eq!(short("LED_Blink_XCP"), "LED_Blink_XCP");
    }

    #[test]
    fn the_client_learns_of_the_reset_button_alone() {
        let mut m = Machine::new();
        run(&mut m, 50);
        m.set_switch(0, true);
        assert!(!m.restarted);
        m.set_switch(1, true);
        assert!(m.restarted);
    }

    #[test]
    fn the_page_and_the_board_talk_on_vcan0() {
        for mut m in each("Buttons_Pot_CAN") {
            the_page_and_the_board_talk_on_vcan0_on(&mut m);
        }
    }

    fn the_page_and_the_board_talk_on_vcan0_on(m: &mut Machine) {
        m.set_pot(4095);
        m.set_switch(0, true);
        run(m, 150);
        let latest = |m: &Machine, id: u32| m.vcan.meaning(&m.vcan.latest[&(id, false)]).unwrap();
        let text = latest(m, 0x120);
        assert!(text.contains("Button1=Pressed") && text.contains("Potentiometer=4095"), "{text}");
        // XCP CONNECT, and the answer of the firmware.
        m.send("7E0#FF00").unwrap();
        run(m, 50);
        let last = |m: &Machine, id: &str| m.vcan.log.iter().rev().find(|l| l.0.contains(id)).map(|l| l.0.clone()).unwrap();
        assert!(last(m, "  7E0  ").ends_with("FF 00   (page)"));
        assert!(last(m, "  7E1  ").contains("]  FF"), "{}", last(m, "  7E1  "));
        // A repeated frame keeps its period in virtual time, also after a reset.
        m.vcan.repeat("321#01", 20, m.now()).unwrap();
        for _ in 0..2 {
            let before = m.vcan.from_page;
            run(m, 200);
            assert_eq!(m.vcan.from_page - before, 10);
            m.reset();
        }
        assert!(m.send("nonsense").is_err());
    }

    /// The frames that About Demo tells the user to send.
    #[test]
    fn commands() {
        for mut m in each("Full_Board_Demo") {
            commands_on(&mut m);
        }
    }

    fn commands_on(m: &mut Machine) {
        m.set_pot(4095);
        run(m, 200);
        assert!(m.lights[0] > 0.95);
        m.send("152#0001FA00").unwrap();
        run(m, 50);
        assert!((m.lights[0] - 0.25).abs() < 0.05, "{:?}", m.lights);
        m.send("152#00000000").unwrap();
        run(m, 50);
        assert!(m.lights[0] > 0.95);
    }

    #[test]
    fn each_press_switches_led2() {
        for mut m in each("Buttons_Pot_CAN") {
            run(&mut m, 100);
            let before = m.lights[1] > 0.5;
            for on in [!before, before, !before] {
                m.set_switch(0, true);
                run(&mut m, 50);
                m.set_switch(0, false);
                run(&mut m, 50);
                assert_eq!(m.lights[1] > 0.5, on);
            }
        }
    }

    #[test]
    fn a_wrong_file_is_refused_and_the_next_one_runs() {
        let mut m = Machine::new();
        m.load("x.elf", b"not an elf".to_vec());
        assert!(!m.loaded() && !m.running && m.status.starts_with("x.elf: "), "{}", m.status);
        m.step();
        m.tick(1.0, Some(1.0), || false);
        m.load(PROGRAMS[0].name, first(m.kit).elf.to_vec());
        run(&mut m, 5);
    }

    #[test]
    fn the_databases_match_the_programs() {
        for p in PROGRAMS.iter().filter(|p| p.xcp()) {
            for mut m in each(p.name) {
                // These speak only when an XCP master does.
                if p.system != System::Bare {
                    m.send("7E0#FF00").unwrap();
                }
                run(&mut m, 1100);
                assert!(!m.vcan.log.is_empty(), "{} is silent", p.name);
                for (line, f) in &m.vcan.log {
                    let text = f.as_ref().and_then(|f| m.vcan.meaning(f));
                    // An XCP frame can be too short for its signals. Then there is only its name.
                    let known = text.is_some_and(|t| t.contains('=') || t.starts_with("Xcp"));
                    assert!(known, "{}: {line}", p.name);
                }
            }
        }
    }

    #[test]
    fn the_list_marks_xcp() {
        assert_eq!(label("LED_Blink_XCP"), "LED_Blink_XCP [xcp]");
        assert_eq!(label("mine.elf"), "mine.elf");
    }

    #[test]
    fn pacing() {
        let mut m = Machine::new();
        for _ in 0..60 {
            m.tick(1.0 / 60.0, Some(2.0), || false);
        }
        let ms = m.now() / STEP;
        assert!((1999..=2000).contains(&ms), "{ms}");
        // A host that is too slow does not collect a debt.
        m.tick(100.0, Some(1.0), || true);
        assert!(m.now() / STEP <= ms + 1);
        m.running = false;
        let t = m.now();
        m.tick(1.0, None, || true);
        assert_eq!(m.now(), t);
        m.reset();
        assert_eq!((m.running, m.status.as_str()), (false, "stopped"));
    }

    /// A program of the user's own stays when the board changes, and the inputs stay as they are.
    #[test]
    fn another_board() {
        let mut m = on(&TC375, "Full_Board_Demo");
        m.set_switch(0, true);
        m.set_pot(4095);
        assert!(!m.change_board(&TC375) && m.change_board(&TC334));
        m.load("mine.elf", first(&TC334).elf.to_vec());
        run(&mut m, 50);
        assert!(m.switches[0] && m.lights[0] > 0.95 && m.now() == 50 * STEP);
        let io = Io::new(m.kit);
        assert!(m.io(&io).len() > 50);
    }
}
