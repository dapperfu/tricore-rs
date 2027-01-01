//! Waveforms of a frame, stepped from one level change to the next, and the output pins.

use serde::{Deserialize, Serialize};
use sim_nets::Drive;
use sim_periph::{Ctx, Port};

/// A bit pattern on one line. Only level changes need an event.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Pulses {
    pub base: u64,
    pub period: u64,
    /// Bit 0 goes out first.
    pub pattern: u128,
    pub len: u8,
    /// The bit at the last level change. `None` before the start.
    at: Option<u8>,
}

impl Pulses {
    pub fn new(base: u64, period: u64, pattern: u128, len: u8) -> Self {
        Pulses {
            base,
            period,
            pattern,
            len,
            at: None,
        }
    }
    fn next_bit(&self) -> u8 {
        let Some(at) = self.at else { return 0 };
        let rest = self.pattern.checked_shr(u32::from(at)).unwrap_or(0);
        let differing = if rest & 1 != 0 { !rest } else { rest };
        let run = differing.trailing_zeros() as u8;
        at.saturating_add(run).min(self.len)
    }
    pub fn next(&self) -> u64 {
        self.base + u64::from(self.next_bit()) * self.period
    }
    pub fn end(&self) -> u64 {
        self.base + u64::from(self.len) * self.period
    }
    /// Goes to the next change and returns the new level, or `None` at the end.
    pub fn step(&mut self) -> Option<bool> {
        let bit = self.next_bit();
        self.at = Some(bit);
        (bit < self.len).then(|| self.pattern.checked_shr(u32::from(bit)).unwrap_or(0) & 1 != 0)
    }
}

/// The clock and data lines of one SPI word.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Shift {
    pub base: u64,
    pub period: u64,
    /// Length of the first clock phase of each bit.
    pub first: u64,
    /// Bit 0 goes out first.
    pub data: u64,
    pub bits: u8,
    /// The leading clock edge shifts and the trailing edge latches, instead of the reverse.
    pub shift_on_leading: bool,
    half: u8,
}

/// What changes at one step of a [`Shift`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edge {
    /// The clock leaves its idle level.
    pub active: bool,
    pub data: Option<bool>,
}

impl Shift {
    pub fn new(base: u64, period: u64, first: u64, data: u64, bits: u8, leading: bool) -> Self {
        Shift {
            base,
            period,
            first,
            data,
            bits,
            shift_on_leading: leading,
            half: 0,
        }
    }
    pub fn next(&self) -> u64 {
        let half = u64::from(self.half);
        self.base + half / 2 * self.period + half % 2 * self.first
    }
    /// `None` at the end, where the clock is back at its idle level.
    pub fn step(&mut self) -> Option<Edge> {
        let bit = self.half / 2;
        if bit >= self.bits {
            return None;
        }
        let starts = self.half.is_multiple_of(2);
        self.half += 1;
        Some(Edge {
            active: starts == self.shift_on_leading,
            data: starts.then(|| self.data.checked_shr(u32::from(bit)).unwrap_or(0) & 1 != 0),
        })
    }
}

/// Puts `bits` bits of `data` in the order in which they appear on the line, and back.
pub(crate) fn line_order(data: u64, bits: u8, msb_first: bool) -> u64 {
    let Some(unused) = 64u32.checked_sub(u32::from(bits)).filter(|u| *u < 64) else {
        return 0;
    };
    if msb_first {
        data.reverse_bits() >> unused
    } else {
        data << unused >> unused
    }
}

/// Output levels. An effect appears only when a level changes.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Pins {
    driven: u32,
    high: u32,
}

impl Pins {
    /// `port` is below 32.
    pub fn set(&mut self, port: Port, high: bool, ctx: &mut Ctx) {
        let bit = 1u32.checked_shl(u32::from(port.0)).unwrap_or(0);
        if self.driven & bit == 0 || (self.high & bit != 0) != high {
            self.driven |= bit;
            self.high = if high {
                self.high | bit
            } else {
                self.high & !bit
            };
            ctx.output(port, Drive::strong(high));
        }
    }
    pub fn level(&self, port: Port) -> bool {
        self.high.checked_shr(u32::from(port.0)).unwrap_or(0) & 1 != 0
    }
}
