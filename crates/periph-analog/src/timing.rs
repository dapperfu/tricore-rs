//! Conversion timing in cycles of fADC, and countdowns that survive clock changes.
//!
//! One conversion takes `(2 + STC + 13) / fADCI + 3 / fADC`. This is the 6793.75 ns that the iLLD
//! example EVADC_DataModification states for STC 256, fADC 160 MHz and fADCI 40 MHz. The data
//! sheet adds `4 / fADCI + 3 / fADC` for each noise reduction step.
use crate::bits::{bit, field};
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime, TickClock};

const CONVERT_CYCLES: u64 = 13;
const STEP_CYCLES: u64 = 4;
const LATCH_TICKS: u64 = 3;

/// Cycles of fADCI in a sample phase, from STCS, STCE or STCF.
pub fn sample_cycles(stc: u32) -> u64 {
    let stc = u64::from(stc);
    2 + if stc < 16 { stc } else { (stc - 15) * 16 }
}

/// Divider from fADC to fADCI, from DIVA. The smallest is 2.
pub fn divider(diva: u32) -> u64 {
    u64::from(diva + 1).max(2)
}

/// Lengths of the two phases of a conversion in cycles of fADC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Phases {
    pub sample: u64,
    pub convert: u64,
}

/// Phases for the analog configuration `ancfg` and the STC and CM fields of an input class.
///
/// With post-calibration only the calibration sample time CALSTC is added, because no local
/// source gives the rest of it.
pub fn group_phases(ancfg: u32, stc: u32, cm: u32) -> Phases {
    let divider = divider(field(ancfg, 20, 5));
    let steps = (1_u64 << cm) - 1;
    let calibration = if bit(ancfg, 6) {
        0
    } else {
        2 * u64::from(field(ancfg, 4, 2) + 1)
    };
    let cycles = CONVERT_CYCLES + u64::from(bit(ancfg, 25)) + steps * STEP_CYCLES + calibration;
    Phases {
        sample: divider * sample_cycles(stc),
        convert: divider * cycles + LATCH_TICKS * (1 + steps),
    }
}

/// Phases of a fast comparison. No local source gives the time after sampling. It is taken from
/// the 12-bit converter with two bits less.
pub fn fast_phases(diva: u32, stcf: u32) -> Phases {
    Phases {
        sample: divider(diva) * sample_cycles(stcf),
        convert: divider(diva) * (CONVERT_CYCLES - 2) + LATCH_TICKS,
    }
}

/// A number of clock cycles that still have to pass. It stands still without a clock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Countdown {
    left: u64,
    since: Option<SimTime>,
}

impl Countdown {
    pub fn new(ticks: u64) -> Self {
        Countdown {
            left: ticks,
            since: None,
        }
    }
    /// Runs from `now`. Returns when it ends.
    pub fn run(&mut self, now: SimTime, rate: Option<Rate>) -> Option<SimTime> {
        self.since = rate.map(|_| now);
        TickClock::new(now, rate?).edge(self.left).ok()
    }
    /// Takes the cycles since `run` into account and stands still.
    pub fn stop(&mut self, now: SimTime, rate: Option<Rate>) {
        if let (Some(since), Some(rate)) = (self.since.take(), rate) {
            let passed = TickClock::new(since, rate).ticks_at(now);
            self.left = self.left.saturating_sub(passed);
        }
    }
}
