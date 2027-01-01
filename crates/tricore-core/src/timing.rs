//! Performance counters and the temporal protection timers.
//!
//! One instruction takes one cycle. This is nominal and not qualified against a chip.
use serde::{Deserialize, Serialize};

const STICKY: u32 = 1 << 31;
const CCTRL_CE: u32 = 1 << 1;

/// CCTRL, and CCNT, ICNT, M1CNT, M2CNT and M3CNT in this order.
///
/// The multi-count registers count stalls and cache events, which the nominal timing does not
/// have. They keep what was written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Counters {
    pub control: u32,
    pub count: [u32; 5],
}

/// Adds to the 31-bit count. Bit 31 becomes set on an overflow and stays set.
fn advance(counter: &mut u32, n: u32) {
    let sum = (*counter & !STICKY).wrapping_add(n);
    *counter = *counter & STICKY | sum;
}

impl Counters {
    pub const fn on(&self) -> bool {
        self.control & CCTRL_CE != 0
    }
    /// `cycles` is below 2^31.
    pub fn tick(&mut self, cycles: u32, instructions: u32) {
        let [ccnt, icnt, ..] = &mut self.count;
        advance(ccnt, cycles);
        advance(icnt, instructions);
    }
}

const TTRAP: u32 = 1 << 16;
const EXPIRED: u32 = 7;

/// TPS_CON and the three countdown timers.
///
/// The header gives the fields only. The behavior rests on the author's knowledge of the
/// architecture: a write to a timer clears its expired flag and starts it, 0 stops it, and TTRAP
/// holds back further traps until no timer is expired.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Temporal {
    pub control: u32,
    pub timer: [u32; 3],
}

impl Temporal {
    pub fn on(&self) -> bool {
        self.timer != [0; 3]
    }
    pub fn start(&mut self, n: usize, value: u32) {
        if let Some(timer) = self.timer.get_mut(n) {
            *timer = value;
            self.control &= !(1 << n);
            if self.control & EXPIRED == 0 {
                self.control &= !TTRAP;
            }
        }
    }
    /// Returns whether a trap is due.
    pub fn tick(&mut self, cycles: u32) -> bool {
        let mut expired = 0;
        for (n, timer) in self.timer.iter_mut().enumerate().filter(|(_, t)| **t != 0) {
            *timer = timer.saturating_sub(cycles);
            expired |= u32::from(*timer == 0) << n;
        }
        self.control |= expired;
        let due = expired != 0 && self.control & TTRAP == 0;
        if due {
            self.control |= TTRAP;
        }
        due
    }
}
