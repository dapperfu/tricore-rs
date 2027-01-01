//! Cycles of a clock that may change or stop.

use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime, TickClock};

/// Converts between time and a cycle count that keeps rising across clock changes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pacer {
    clock: Option<TickClock>,
    /// Cycle count at the last clock change.
    base: u64,
}

impl Pacer {
    pub fn new(now: SimTime, rate: Rate) -> Self {
        Pacer {
            clock: Some(TickClock::new(now, rate)),
            base: 0,
        }
    }
    pub fn cycle(&self, now: SimTime) -> u64 {
        let since = self.clock.as_ref().map_or(0, |c| c.ticks_at(now));
        self.base.saturating_add(since)
    }
    /// Time of a cycle. `None` while the clock stands still.
    pub fn time(&self, cycle: u64) -> Option<SimTime> {
        let clock = self.clock.as_ref()?;
        clock.edge(cycle.saturating_sub(self.base)).ok()
    }
    pub fn change(&mut self, now: SimTime, rate: Option<Rate>) {
        if rate != self.clock.as_ref().map(TickClock::rate) {
            self.base = self.cycle(now);
            self.clock = rate.map(|r| TickClock::new(now, r));
        }
    }
}
