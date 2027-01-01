//! Index arithmetic of the receive and event FIFOs.

use super::layout::{bit, bits};
use serde::{Deserialize, Serialize};

/// What happened when an element was added.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put {
    Stored { index: u32, fill: u32 },
    Lost,
}

/// Purpose: One ring of elements in the message RAM, filled by the node and emptied by software.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ring {
    get: u32,
    fill: u32,
    lost: bool,
}

/// Start address, size and watermark from RXF0C, RXF1C or TXEFC, which share one layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingConfig {
    pub start: u32,
    pub size: u32,
    pub watermark: u32,
    pub overwrite: bool,
}

impl RingConfig {
    pub fn new(word: u32, max: u32) -> Self {
        RingConfig {
            start: word & 0xFFFC,
            size: bits(word, 16, 7).min(max),
            watermark: bits(word, 24, 7),
            overwrite: bit(word, 31),
        }
    }
}

impl Ring {
    pub fn put(&mut self, config: &RingConfig) -> Put {
        let size = config.size;
        if size == 0 || self.fill >= size && !config.overwrite {
            self.lost = true;
            return Put::Lost;
        }
        let index = (self.get + self.fill) % size;
        if self.fill >= size {
            self.get = (self.get + 1) % size;
        } else {
            self.fill += 1;
        }
        Put::Stored {
            index,
            fill: self.fill,
        }
    }
    /// Software has read the elements up to `index`.
    pub fn acknowledge(&mut self, index: u32, size: u32) {
        if size == 0 || index >= size {
            return;
        }
        let read = (index + size - self.get % size) % size + 1;
        if read <= self.fill {
            self.fill -= read;
            self.get = (index + 1) % size;
        }
    }
    pub fn is_empty(&self) -> bool {
        self.fill == 0
    }
    pub fn clear_lost(&mut self) {
        self.lost = false;
    }
    /// Fill level, get index, put index, full and lost, as in RXF0S, RXF1S and TXEFS.
    pub fn status(&self, size: u32) -> u32 {
        let put = (self.get + self.fill).checked_rem(size).unwrap_or(0);
        let full = size != 0 && self.fill >= size;
        self.fill | self.get << 8 | put << 16 | u32::from(full) << 24 | u32::from(self.lost) << 25
    }
}
