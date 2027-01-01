//! Protocol errors and fault confinement.

use serde::{Deserialize, Serialize};

/// Protocol errors of CAN.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CanError {
    Stuff,
    Form,
    Ack,
    /// Sent recessive, saw dominant.
    Bit1,
    /// Sent dominant, saw recessive.
    Bit0,
    Crc,
}

/// Fault confinement counters, with the rules of CAN 2.0 and ISO 11898-1.
///
/// Assumptions: The value of the transmit counter in bus-off is not documented locally. It keeps
/// the last value that fits in the register.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Confinement {
    pub tec: u16,
    pub rec: u16,
    pub bus_off: bool,
}

impl Confinement {
    pub fn passive(&self) -> bool {
        self.tec >= 128 || self.rec >= 128
    }
    /// At least one counter reached the error warning limit of 96.
    pub fn warning(&self) -> bool {
        self.tec >= 96 || self.rec >= 96
    }
    /// Raises the transmit counter. Returns whether the node went bus-off.
    pub fn tx_error(&mut self, by: u16) -> bool {
        let tec = self.tec.saturating_add(by);
        if tec <= 255 {
            self.tec = tec;
            return false;
        }
        let first = !self.bus_off;
        self.bus_off = true;
        self.rec = 0;
        first
    }
    pub fn rx_error(&mut self, by: u16) {
        // The counter stops once the node is passive.
        if self.rec < 128 {
            self.rec = (self.rec + by).min(255);
        }
    }
    pub fn tx_ok(&mut self) {
        self.tec = self.tec.saturating_sub(1);
    }
    pub fn rx_ok(&mut self) {
        // The standard allows any value from 119 to 127 here. This model uses 127.
        self.rec = if self.rec > 127 {
            127
        } else {
            self.rec.saturating_sub(1)
        };
    }
}
