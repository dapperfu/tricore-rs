//! The board on tricore-rs: firmware, LEDs, buttons, potentiometer and CAN.

use crate::Kit;
use sim_board::{
    Action, Board, BoardOptions, CAN_NETWORK, CanEntry, CanFrame, CanNode, LedState, Stimulus,
};
use sim_kernel::SimTime;
use sim_mcu::{Boot, Observer, Stop};
use sim_nets::NetState;
use tricore_debug::Firmware;

/// Full travel of the potentiometer, as the converter of the chip sees it.
pub const POT_MAX: u16 = 4095;
/// Voltage at the end of the potentiometer.
pub const POT_MICROVOLTS: i64 = 3_300_000;
pub const PS_PER_NS: u64 = 1000;
/// A click is at least this long in virtual time (ns), so that firmware which filters its button
/// sees it at any speed.
const MIN_PRESS: u64 = 50_000_000;
/// BUTTON1 at P00.7 and RESET at /PORST, as the board definition names them.
pub const BUTTONS: [&str; 2] = ["BUTTON1", "RESET"];
/// The LEDs that firmware controls, as the board definition names them.
pub const LEDS: [&str; 3] = ["LED1", "LED2", "LED3"];

/// Everything outside the board: a node at the usual rates, with more nodes behind it that
/// acknowledge its frames.
pub const OUTSIDE: CanNode = CanNode {
    bit_rate: 500_000,
    data_rate: Some(2_000_000),
    silent: false,
    crowd: true,
};

/// What the user can do to the board.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Input {
    /// 0 to `POT_MAX`.
    Pot(u16),
    /// Press or release one of `BUTTONS`.
    Button(usize, bool),
}

/// What can be seen of the board after a run.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Seen {
    /// Share of the run in which each of `LEDS` was lit, 0 to 1.
    pub leds: [f32; 3],
    pub button1: bool,
    pub pot: u16,
}

/// Something on the CAN bus.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Traffic {
    /// Virtual time in ns.
    pub t: u64,
    pub entry: CanEntry,
}

struct Lamp {
    net: String,
    active_high: bool,
    lit: bool,
    /// When `lit` was last counted.
    since: u64,
    /// Lit time in ps since the last reading.
    sum: u64,
}

impl Lamp {
    fn turn(&mut self, now: u64, lit: bool) {
        if self.lit {
            self.sum += now.saturating_sub(self.since);
        }
        self.since = now;
        self.lit = lit;
    }
}

/// Purpose: Measure how long each LED is lit.
/// Rationale: Firmware dims LEDs with a PWM of 1 kHz and more. One look per millisecond would show
/// a random level, and the eye sees the average.
/// Requirements: None
/// Plans: 23@plans/20270101_142045_aurix-tc375-sil-gui.md
pub struct Lamps {
    lamps: Vec<Lamp>,
    /// Time of the last reading.
    start: u64,
}

impl Observer for Lamps {
    fn net_change(&mut self, t: SimTime, net: &str, state: NetState) {
        for lamp in self.lamps.iter_mut().filter(|l| l.net == net) {
            let lit = LedState::of(state, lamp.active_high) == LedState::On;
            lamp.turn(t.0, lit);
        }
    }
}

impl Lamps {
    fn new(board: &Board) -> Result<Self, String> {
        let known = board.leds();
        let lamp = |name: &&str| {
            let led = known.iter().find(|l| l.name == **name);
            let led = led.ok_or_else(|| format!("this board has no {name}"))?;
            Ok(Lamp {
                net: board.net_name(&led.net).unwrap_or(&led.net).to_owned(),
                active_high: led.active_high.unwrap_or(false),
                lit: led.state == LedState::On,
                since: board.now().0,
                sum: 0,
            })
        };
        Ok(Self {
            lamps: LEDS.iter().map(lamp).collect::<Result<_, String>>()?,
            start: board.now().0,
        })
    }

    /// The lit share since the last call. `None` if no time has passed.
    fn read(&mut self, now: u64) -> Option<[f32; 3]> {
        let span = now.checked_sub(self.start).filter(|s| *s > 0)?;
        self.start = now;
        let mut out = [0.0; 3];
        for (share, lamp) in out.iter_mut().zip(&mut self.lamps) {
            lamp.turn(now, lamp.lit);
            *share = (lamp.sum as f64 / span as f64).min(1.0) as f32;
            lamp.sum = 0;
        }
        Some(out)
    }
}

/// The simulated board with a program.
pub struct Chip {
    pub board: Board,
    pub lamps: Lamps,
    seen: Seen,
    /// Next entry of the CAN log.
    cursor: u64,
    /// Virtual time (ns) of the last press of each button.
    pressed: [u64; 2],
    /// When to let a button go that was released early.
    release: [Option<u64>; 2],
}

impl Chip {
    /// Loads an ELF file and starts it at its entry, as `tricore-sim run` does.
    pub fn new(kit: &Kit, elf: &[u8]) -> Result<Self, String> {
        let firmware = Firmware::parse(elf).map_err(|e| e.to_string())?;
        let boot = firmware.image.entry.map_or(Boot::Header, Boot::Entry);
        let options = BoardOptions {
            boot,
            ..BoardOptions::default()
        };
        let mut board = Board::new(kit.board, options)?;
        for block in firmware.image.blocks() {
            let loaded = board.mcu_mut().load(block.address, &block.data);
            loaded.map_err(|e| e.to_string())?;
        }
        board.reset()?;
        Ok(Self {
            lamps: Lamps::new(&board)?,
            board,
            seen: Seen::default(),
            cursor: 0,
            pressed: [0; 2],
            release: [None; 2],
        })
    }

    /// Virtual time in ns.
    pub fn now(&self) -> u64 {
        self.board.now().0 / PS_PER_NS
    }

    /// Runs to `until` (ns). An error if the simulation cannot go on.
    pub fn run(&mut self, until: u64) -> Result<(), String> {
        while self.now() < until {
            let before = self.board.now();
            let stop = self
                .board
                .run_until(SimTime(until * PS_PER_NS), &mut self.lamps)?;
            match stop {
                Stop::Limit | Stop::Idle | Stop::Requested if self.board.now() > before => {}
                other => return Err(ended(&other)),
            }
        }
        Ok(())
    }

    /// Lets a button go if its time has come. To be called between runs.
    pub fn settle(&mut self) -> Result<(), String> {
        let now = self.now();
        for n in 0..BUTTONS.len() {
            if self.release[n].is_some_and(|at| at <= now) {
                self.button(n, false)?;
            }
        }
        Ok(())
    }

    fn button(&mut self, n: usize, pressed: bool) -> Result<(), String> {
        self.release[n] = None;
        if n == 0 {
            self.seen.button1 = pressed;
        }
        let name = BUTTONS[n].to_owned();
        self.board.apply(&match pressed {
            true => Action::Press(name),
            false => Action::Release(name),
        })
    }

    pub fn input(&mut self, input: Input) -> Result<(), String> {
        match input {
            Input::Pot(travel) => {
                let travel = travel.min(POT_MAX);
                self.seen.pot = travel;
                let volts = Stimulus::Volts(microvolts(travel));
                self.board.apply(&Action::Set("POT".to_owned(), volts))
            }
            Input::Button(n, true) => {
                self.pressed[n] = self.now();
                self.button(n, true)
            }
            Input::Button(n, false) => {
                self.release[n] = Some(self.pressed[n] + MIN_PRESS);
                self.settle()
            }
        }
    }

    pub fn seen(&mut self) -> Seen {
        if let Some(leds) = self.lamps.read(self.board.now().0) {
            self.seen.leds = leds;
        }
        self.seen
    }

    /// What has happened on the CAN bus since the last call.
    pub fn traffic(&mut self) -> Vec<Traffic> {
        let Some(bus) = self.board.can_network(CAN_NETWORK) else {
            return Vec::new();
        };
        let (entries, _, next) = bus.since(self.cursor);
        self.cursor = next;
        let traffic = |(t, entry): &(SimTime, CanEntry)| Traffic {
            t: t.0 / PS_PER_NS,
            entry: entry.clone(),
        };
        entries.iter().map(traffic).collect()
    }

    /// Puts a frame from outside on the CAN bus.
    pub fn send(&mut self, frame: CanFrame) -> Result<(), String> {
        let action = Action::Can(Some(CAN_NETWORK.to_owned()), frame);
        self.board.apply(&action)
    }
}

/// Voltage of the potentiometer at a position.
pub fn microvolts(travel: u16) -> i64 {
    i64::from(travel) * POT_MICROVOLTS / i64::from(POT_MAX)
}

/// Why the simulation is over, for the status line.
pub fn ended(stop: &Stop) -> String {
    match stop {
        Stop::Unsupported { core, pc, what } => match core {
            Some(core) => {
                format!(
                    "stopped, tricore-rs has no model for this: {what} (CPU{core} at 0x{pc:08X})"
                )
            }
            None => format!("stopped, tricore-rs has no model for this: {what}"),
        },
        Stop::Debug { core, pc } => {
            format!("stopped at a DEBUG instruction (CPU{core} at 0x{pc:08X})")
        }
        other => format!("stopped: {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{KITS, tests::program};

    const MS: u64 = 1_000_000;

    fn chip(kit: &Kit, name: &str) -> Chip {
        let elf = std::fs::read(program(kit, name)).unwrap();
        let mut chip = Chip::new(kit, &elf).unwrap();
        chip.board.join_can(Some(CAN_NETWORK), OUTSIDE).unwrap();
        chip
    }

    /// Runs on and returns what was seen in the last of `ms` milliseconds.
    fn run(chip: &mut Chip, ms: u64) -> Seen {
        for _ in 0..ms {
            chip.settle().unwrap();
            chip.seen();
            let until = chip.now() + MS;
            chip.run(until).unwrap();
        }
        chip.seen()
    }

    /// LED1 follows the potentiometer, with PWM, and BUTTON1 switches LED2.
    #[test]
    fn inputs_reach_the_leds() {
        KITS.into_iter().for_each(inputs_reach_the_leds_of);
    }

    fn inputs_reach_the_leds_of(kit: &Kit) {
        let mut c = chip(kit, "Buttons_Pot_CAN");
        c.input(Input::Pot(POT_MAX)).unwrap();
        assert!(run(&mut c, 200).leds[0] > 0.95);
        c.input(Input::Pot(0)).unwrap();
        assert!(run(&mut c, 100).leds[0] < 0.05);
        c.input(Input::Pot(POT_MAX / 2)).unwrap();
        let half = run(&mut c, 100);
        assert!((half.leds[0] - 0.5).abs() < 0.05, "{half:?}");
        assert_eq!(half.pot, POT_MAX / 2);

        // A click that is over at once still lasts long enough.
        let before = half.leds[1];
        c.input(Input::Button(0, true)).unwrap();
        c.input(Input::Button(0, false)).unwrap();
        assert!(run(&mut c, 20).button1);
        let after = run(&mut c, 100);
        assert!(!after.button1);
        assert!((after.leds[1] - before).abs() > 0.9, "{before} {after:?}");
    }

    /// The chip stands still while RESET is pressed. Then the program starts again, the time goes
    /// on, and the inputs stay as they are.
    #[test]
    fn reset_button() {
        KITS.into_iter().for_each(reset_button_of);
    }

    fn reset_button_of(kit: &Kit) {
        let mut c = chip(kit, "Buttons_Pot_CAN");
        c.input(Input::Pot(POT_MAX)).unwrap();
        run(&mut c, 200);
        let count = |c: &mut Chip| {
            let all = c.traffic();
            let last = all.iter().rev().find_map(|t| match t.entry {
                CanEntry::Received(f) if f.id == 288 => Some(f.data[0]),
                _ => None,
            });
            last.unwrap()
        };
        let before = count(&mut c);
        c.input(Input::Button(1, true)).unwrap();
        // tricore-rs has no model of the reset output at ESR0, which would light LED3.
        assert_eq!(run(&mut c, 30).leds, [0.0; 3]);
        c.traffic();
        assert_eq!(run(&mut c, 30).leds, [0.0; 3]);
        assert!(c.traffic().is_empty());
        c.input(Input::Button(1, false)).unwrap();
        let seen = run(&mut c, 100);
        assert!(count(&mut c) < before);
        assert!(c.now() == 360 * MS && seen.leds[0] > 0.95, "{seen:?}");
    }
}
