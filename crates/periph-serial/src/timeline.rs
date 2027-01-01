//! Ticks of a divided clock, kept in phase when the clock changes or stops.

use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime, TickClock};

/// Counts ticks from a start time. Without a clock the count stands still.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Timeline {
    clock: Option<TickClock>,
    /// Ticks that passed before the epoch of `clock`.
    offset: u64,
}

impl Timeline {
    pub fn new(start: SimTime, rate: Option<Rate>) -> Self {
        Timeline {
            clock: rate.map(|r| TickClock::new(start, r)),
            offset: 0,
        }
    }
    /// Time of a tick. `None` while the clock is stopped.
    pub fn time(&self, tick: u64) -> Option<SimTime> {
        let clock = self.clock.as_ref()?;
        clock.edge(tick.saturating_sub(self.offset)).ok()
    }
    /// The last tick at or before `t`.
    pub fn tick(&self, t: SimTime) -> u64 {
        let passed = self.clock.as_ref().map_or(0, |c| c.ticks_at(t));
        self.offset.saturating_add(passed)
    }
    /// The first tick at or after `t`.
    pub fn next(&self, t: SimTime) -> u64 {
        let tick = self.tick(t);
        match self.time(tick) {
            Some(at) if at < t => tick.saturating_add(1),
            _ => tick,
        }
    }
    /// Moves `t` to the next edge of the clock.
    pub fn align(&self, t: SimTime) -> SimTime {
        self.time(self.next(t)).map_or(t, |at| at.max(t))
    }
    /// Continues with another rate. The started tick begins anew.
    pub fn change(&mut self, now: SimTime, rate: Option<Rate>) {
        if self.clock.map(|c| c.rate()) != rate {
            self.offset = self.tick(now);
            self.clock = rate.map(|r| TickClock::new(now, r));
        }
    }
}
