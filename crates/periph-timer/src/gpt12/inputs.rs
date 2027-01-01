//! Input selection with PISEL and the edges of the selected inputs.
use super::State;
use crate::regs::{bit, field};
use sim_periph::{Ctx, Port};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    In,
    Eud,
}

/// A selected input. The timers are numbered from T2 on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Timer(usize, Signal),
    Capin,
}

/// Names of the inputs in the order of their indices, with position and width of the PISEL
/// field.
const SELECT: [(&str, u32, u32); 11] = [
    ("T2IN", 0, 1),
    ("T2EUD", 1, 1),
    ("T3IN", 2, 2),
    ("T3EUD", 4, 2),
    ("T4IN", 6, 2),
    ("T4EUD", 8, 2),
    ("T5IN", 10, 1),
    ("T5EUD", 11, 1),
    ("T6IN", 12, 1),
    ("T6EUD", 13, 1),
    ("CAPIN", 14, 2),
];
const CAPIN: usize = 10;

pub const FIRST_INPUT: u16 = 0x10;
/// Port numbers for each input, one per letter.
const CHOICES: u16 = 4;
pub const INPUTS: u16 = SELECT.len() as u16 * CHOICES;

impl Input {
    pub fn index(self) -> u32 {
        match self {
            Input::Timer(n, Signal::In) => 2 * n as u32,
            Input::Timer(n, Signal::Eud) => 2 * n as u32 + 1,
            Input::Capin => CAPIN as u32,
        }
    }
    fn of(index: usize) -> Self {
        match index {
            CAPIN => Input::Capin,
            n if n % 2 == 0 => Input::Timer(n / 2, Signal::In),
            n => Input::Timer(n / 2, Signal::Eud),
        }
    }
}

pub fn port(name: &str) -> Option<Port> {
    SELECT.iter().enumerate().find_map(|(k, (base, _, width))| {
        let letter = name.strip_prefix(base)?;
        // CAPINC and CAPIND are internal read triggers.
        let count = if k == CAPIN { 2 } else { 1 << width };
        let n = (0..count).find(|n| letter.as_bytes() == [b'A' + *n])?;
        Some(Port(FIRST_INPUT + k as u16 * CHOICES + u16::from(n)))
    })
}

impl State {
    /// Compares the selected inputs with their last levels and handles the edges.
    pub(super) fn refresh_inputs(&mut self, ctx: &mut Ctx) {
        if !self.kernel.clocked() {
            return;
        }
        for (k, (_, at, width)) in SELECT.iter().enumerate() {
            let choice = field(self.pisel, *at, *width);
            let level = self.pins >> (k as u32 * u32::from(CHOICES) + choice) & 1 != 0;
            if level == bit(self.selected, k as u32) {
                continue;
            }
            self.selected ^= 1 << k;
            match Input::of(k) {
                Input::Timer(n, Signal::In) => self.in_edge(n, level, ctx),
                Input::Timer(n, Signal::Eud) => self.eud_edge(n, level, ctx),
                Input::Capin => self.capin_edge(level, ctx),
            }
        }
        // A gate can have opened or closed.
        self.restart();
    }
}
