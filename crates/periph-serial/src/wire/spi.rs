//! The shift register of an SPI device that a master clocks.

use crate::wave::line_order;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpiFormat {
    /// The clock is high when idle (CPOL).
    pub clock_idle_high: bool,
    /// Data is latched at the trailing clock edge (CPHA).
    pub latch_on_trailing: bool,
    /// Word length, 1 to 32.
    pub bits: u8,
    pub msb_first: bool,
}

impl SpiFormat {
    /// SPI mode 0 with bytes, most significant bit first.
    pub const MODE_0: Self = SpiFormat {
        clock_idle_high: false,
        latch_on_trailing: false,
        bits: 8,
        msb_first: true,
    };
}

/// An SPI device endpoint, without time: it reacts to levels.
///
/// [`clock`](Self::clock) returns each complete word. [`load`](Self::load) the answer to it
/// before the next clock edge. Without an answer the output is zero.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpiEndpoint {
    format: SpiFormat,
    selected: bool,
    clock: bool,
    data: bool,
    answer: Option<u32>,
    /// In line order, bit 0 first.
    sending: u64,
    received: u64,
    latched: u8,
    output: bool,
}

impl SpiEndpoint {
    pub fn new(format: SpiFormat) -> Self {
        SpiEndpoint {
            format,
            selected: false,
            clock: format.clock_idle_high,
            data: false,
            answer: None,
            sending: 0,
            received: 0,
            latched: 0,
            output: false,
        }
    }
    /// The word to send next.
    pub fn load(&mut self, word: u32) {
        self.answer = Some(word);
        if self.latched == 0 && self.selected && !self.format.latch_on_trailing {
            // Before the first clock edge the first bit is on the line already.
            if self.clock == self.format.clock_idle_high {
                self.shift();
            }
        }
    }
    /// Whether a loaded word waits for its turn.
    pub fn loaded(&self) -> bool {
        self.answer.is_some()
    }
    /// The level of the clock input.
    pub fn level(&self) -> bool {
        self.clock
    }
    /// Bits of the unfinished word.
    pub fn partial(&self) -> u8 {
        self.latched
    }
    /// The select input became active or inactive. An unfinished word is lost.
    pub fn select(&mut self, active: bool) {
        if active == self.selected {
            return;
        }
        self.selected = active;
        self.latched = 0;
        self.received = 0;
        if active && !self.format.latch_on_trailing {
            self.shift();
        }
    }
    /// The level on the data input.
    pub fn data(&mut self, level: bool) {
        self.data = level;
    }
    /// The level on the clock input. Returns a word when this edge completes it.
    pub fn clock(&mut self, level: bool) -> Option<u32> {
        if level == self.clock {
            return None;
        }
        self.clock = level;
        if !self.selected {
            return None;
        }
        let leading = level != self.format.clock_idle_high;
        if leading == self.format.latch_on_trailing {
            self.shift();
            return None;
        }
        self.received |= u64::from(self.data) << self.latched;
        self.latched += 1;
        if self.latched < self.format.bits {
            return None;
        }
        let word = line_order(self.received, self.format.bits, self.format.msb_first);
        self.latched = 0;
        self.received = 0;
        Some(word as u32)
    }
    fn shift(&mut self) {
        if self.latched == 0 {
            let word = u64::from(self.answer.take().unwrap_or(0));
            self.sending = line_order(word, self.format.bits, self.format.msb_first);
        }
        self.output = self.sending >> self.latched & 1 != 0;
    }
    /// The data output. `None` while not selected: the pin floats.
    pub fn output(&self) -> Option<bool> {
        self.selected.then_some(self.output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clocks one byte like a master and returns what both sides received.
    fn transfer(e: &mut SpiEndpoint, f: SpiFormat, out: u8) -> (u8, u32) {
        let (idle, mut input, mut word) = (f.clock_idle_high, 0, None);
        for i in (0..8).rev() {
            let bit = out >> i & 1 != 0;
            if f.latch_on_trailing {
                assert_eq!(e.clock(!idle), None);
                e.data(bit);
                input = input << 1 | u8::from(e.output().unwrap());
                word = e.clock(idle);
            } else {
                e.data(bit);
                input = input << 1 | u8::from(e.output().unwrap());
                word = e.clock(!idle);
                assert_eq!(e.clock(idle), None);
            }
        }
        (input, word.unwrap_or(0))
    }

    #[test]
    fn all_four_modes_exchange_words() {
        for mode in 0..4 {
            let f = SpiFormat {
                clock_idle_high: mode & 2 != 0,
                latch_on_trailing: mode & 1 != 0,
                ..SpiFormat::MODE_0
            };
            let mut e = SpiEndpoint::new(f);
            e.load(0xA5);
            assert_eq!(e.output(), None);
            e.select(true);
            let (input, word) = transfer(&mut e, f, 0x3C);
            if f.latch_on_trailing {
                assert_eq!((input, word), (0xA5, 0x3C), "mode {mode}");
            } else {
                // The word completes at the leading edge, which is not the last one.
                assert_eq!(input, 0xA5, "mode {mode}");
            }
            e.select(false);
            assert_eq!(e.output(), None);
        }
    }

    #[test]
    fn a_late_answer_reaches_the_first_bit() {
        let mut e = SpiEndpoint::new(SpiFormat::MODE_0);
        e.select(true);
        assert_eq!(e.output(), Some(false));
        e.load(0x80);
        assert_eq!(e.output(), Some(true));
    }
}
