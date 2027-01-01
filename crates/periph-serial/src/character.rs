//! The frame of one asynchronous character: start bit, data, parity and stop bits.

use crate::wave::line_order;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Parity {
    Even,
    Odd,
}

impl Parity {
    /// The parity bit for these data bits.
    pub(crate) fn bit(self, data: u64) -> bool {
        (data.count_ones() & 1 != 0) != (self == Parity::Odd)
    }
}

/// Up to 16 data bits and 7 stop bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CharacterFormat {
    pub data_bits: u8,
    pub parity: Option<Parity>,
    pub stop_bits: u8,
    pub msb_first: bool,
}

impl CharacterFormat {
    /// Eight data bits, no parity, one stop bit.
    pub const EIGHT_N_ONE: Self = CharacterFormat {
        data_bits: 8,
        parity: None,
        stop_bits: 1,
        msb_first: false,
    };
    pub(crate) fn len(self) -> u8 {
        1 + self.data_bits + u8::from(self.parity.is_some()) + self.stop_bits
    }
    /// The levels on the line. Bit 0 comes first.
    pub(crate) fn encode(self, data: u16) -> u64 {
        let data = line_order(u64::from(data), self.data_bits, self.msb_first);
        let mut at = 1 + u32::from(self.data_bits);
        let mut line = data << 1;
        if let Some(parity) = self.parity {
            line |= u64::from(parity.bit(data)) << at;
            at += 1;
        }
        line | ((1 << self.stop_bits) - 1) << at
    }
    pub(crate) fn decode(self, line: u64) -> Character {
        let data = (line >> 1) & ((1 << self.data_bits) - 1);
        let mut rest = line >> (1 + self.data_bits);
        let mut parity_error = false;
        if let Some(parity) = self.parity {
            parity_error = (rest & 1 != 0) != parity.bit(data);
            rest >>= 1;
        }
        let stop = (1 << self.stop_bits) - 1;
        Character {
            data: line_order(data, self.data_bits, self.msb_first) as u16,
            parity_error,
            framing_error: rest & stop != stop,
        }
    }
}

/// A received character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Character {
    pub data: u16,
    pub parity_error: bool,
    /// A stop bit was low.
    pub framing_error: bool,
}
