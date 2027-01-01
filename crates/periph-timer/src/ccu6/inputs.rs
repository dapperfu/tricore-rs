//! Input selection (PISEL0, PISEL2) and what the edges of the selected inputs do.
use super::{State, flag};
use crate::regs::{bit, field};
use sim_periph::{Ctx, Port};

/// The selected inputs, in the order of the PISEL0 fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Cc60 = 0,
    Cc61 = 1,
    Cc62 = 2,
    Ctrap = 3,
    Ccpos0 = 4,
    Ccpos1 = 5,
    Ccpos2 = 6,
    T12hr = 7,
    T13hr = 8,
}

const ALL: [Input; 9] = [
    Input::Cc60,
    Input::Cc61,
    Input::Cc62,
    Input::Ctrap,
    Input::Ccpos0,
    Input::Ccpos1,
    Input::Ccpos2,
    Input::T12hr,
    Input::T13hr,
];

/// Port numbers: eight for each input, one per letter.
pub const FIRST_INPUT: u16 = 0x10;
const CHOICES: u16 = 8;
const PEERS: u16 = 9 * CHOICES;
pub const INPUTS: u16 = PEERS + PEER_NAMES.len() as u16;

/// Signals of CCU61 that CCU60 can send to its TRIG outputs.
const PEER_NAMES: [&str; 6] = [
    "PEER_COUT63",
    "PEER_CC60",
    "PEER_CC61",
    "PEER_CC62",
    "PEER_SR1",
    "PEER_SR3",
];

impl Input {
    /// Name without the letter, and number of choices.
    fn name(self) -> (&'static str, u16) {
        match self {
            Input::Cc60 => ("CC60IN", 4),
            Input::Cc61 => ("CC61IN", 4),
            Input::Cc62 => ("CC62IN", 4),
            Input::Ctrap => ("CTRAP", 4),
            Input::Ccpos0 => ("CCPOS0", 4),
            Input::Ccpos1 => ("CCPOS1", 4),
            Input::Ccpos2 => ("CCPOS2", 4),
            Input::T12hr => ("T12HR", 8),
            Input::T13hr => ("T13HR", 8),
        }
    }
}

pub fn port(name: &str) -> Option<Port> {
    let at = |n: u16| Port(FIRST_INPUT + n);
    if let Some(n) = PEER_NAMES.iter().position(|p| *p == name) {
        return Some(at(PEERS + n as u16));
    }
    ALL.iter().find_map(|&input| {
        let (base, count) = input.name();
        let letter = name.strip_prefix(base)?;
        let n = (0..count).find(|n| letter.as_bytes() == [b'A' + *n as u8])?;
        Some(at(input as u16 * CHOICES + n))
    })
}

impl State {
    /// The number of the selected letter.
    pub(super) fn selection(&self, input: Input) -> u32 {
        match input {
            Input::T12hr => field(self.pisel[0], 14, 2) + 4 * field(self.pisel[1], 6, 1),
            Input::T13hr => field(self.pisel[1], 0, 2) + 4 * field(self.pisel[1], 7, 1),
            _ => field(self.pisel[0], 2 * input as u32, 2),
        }
    }
    pub(super) fn peer(&self, n: u32) -> bool {
        self.pins >> (u32::from(PEERS) + n) & 1 != 0
    }
    pub(super) fn input_level(&self, input: Input) -> bool {
        bit(self.selected, input as u32)
    }
    fn selected_pin(&self, input: Input) -> bool {
        let n = self.selection(input);
        if input == Input::Ctrap && n == 1 {
            // CTRAPB is WHE_N of the same unit.
            return !bit(self.is, flag::WHE);
        }
        self.pins >> (input as u32 * u32::from(CHOICES) + n) & 1 != 0
    }
    pub(super) fn set_pin(&mut self, index: u16, level: bool, ctx: &mut Ctx) {
        let old = self.pins;
        self.pins = old & !(1 << index) | u128::from(level) << index;
        // PEER_SR1 and PEER_SR3 are pulses. A rising edge passes one on.
        if self.pins & !old != 0 {
            for (n, value) in [(4, 5), (5, 7)] {
                if index == PEERS + n {
                    for k in (0..3).filter(|k| field(self.mosel, 3 * k, 3) == value) {
                        super::pulse(super::CCU6_TRIG + k as u16, ctx);
                    }
                }
            }
        }
        self.refresh_inputs(ctx);
    }
    /// Compares the selected inputs with their last levels and handles the edges.
    pub(super) fn refresh_inputs(&mut self, ctx: &mut Ctx) {
        if !self.kernel.clocked() {
            return;
        }
        let mut changed = 0;
        for input in ALL {
            let level = self.selected_pin(input);
            if level != self.input_level(input) {
                self.selected ^= 1 << input as u32;
                changed |= 1 << input as u32;
            }
        }
        for (n, input) in [Input::Cc60, Input::Cc61, Input::Cc62]
            .into_iter()
            .enumerate()
        {
            if bit(changed, input as u32) {
                self.capture(n, self.input_level(input), ctx);
            }
        }
        if field(changed, Input::Ccpos0 as u32, 3) != 0 {
            self.sync_t13(7, self.t12.down, ctx);
            self.hall_source(0, ctx);
        }
        for input in [Input::T12hr, Input::T13hr] {
            if bit(changed, input as u32) {
                self.external_run(input, self.input_level(input), ctx);
            }
        }
        self.update_trap(ctx);
    }

    /// Double register capture, modes 4 to 7.
    ///
    /// Reference: iLLD `IfxCcu6_T12ChannelMode`. Modes 5 to 7 store T12 in the shadow register
    /// and the old shadow value in CC6xR, at a rising, a falling and any edge. Its comments name
    /// the edges of modes 5 and 6 inconsistently; this is from knowledge of the CCU6.
    fn capture(&mut self, n: usize, rising: bool, ctx: &mut Ctx) {
        let now = self.t12.value & 0xFFFF;
        let hit = match (self.mode(n), rising) {
            (4, true) => {
                self.active.compare[n] = now;
                true
            }
            (4, false) => {
                self.shadow.compare[n] = now;
                true
            }
            (5, true) | (6, false) | (7, _) => {
                self.active.compare[n] = std::mem::replace(&mut self.shadow.compare[n], now);
                true
            }
            _ => false,
        };
        if hit {
            self.raise(2 * n as u32 + u32::from(!rising), ctx);
        }
    }
    /// T1xHR: sets the run bit (T1xRSEL) or counts (ISCNT1x).
    pub(super) fn external_run(&mut self, input: Input, rising: bool, ctx: &mut Ctx) {
        let edge = if rising { 1 } else { 2 };
        let t12 = input == Input::T12hr;
        let timer = if t12 { &self.t12 } else { &self.t13 };
        // ISCNT1x is 2 for rising and 3 for falling edges.
        let counts = timer.running && timer.source == edge + 1;
        let starts = field(self.tctr2, if t12 { 8 } else { 10 }, 2) & edge != 0;
        match (t12, counts) {
            (true, true) => self.count_t12(1, ctx),
            (false, true) => self.count_t13(1, ctx),
            _ => {}
        }
        match (t12, starts) {
            (true, true) => self.start_t12(ctx),
            (false, true) => self.start_t13(ctx),
            _ => {}
        }
    }
}
