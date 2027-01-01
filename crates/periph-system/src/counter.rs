//! A counter that runs on a clock without an event per tick.
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime, TickClock};

/// Counts the edges of a clock, and keeps its count when the clock changes or stops.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Counter {
    base: u64,
    clock: Option<TickClock>,
}

impl Counter {
    /// Wraps at 2^64, as the STM does.
    pub fn count(&self, now: SimTime) -> u64 {
        let ticks = self.clock.map_or(0, |c| c.ticks_at(now));
        self.base.wrapping_add(ticks)
    }
    /// Continues from the present count. The first edge comes one full period later.
    pub fn set_rate(&mut self, now: SimTime, rate: Option<Rate>) {
        self.base = self.count(now);
        self.clock = rate.map(|r| TickClock::new(now, r));
    }
    pub fn restart(&mut self, now: SimTime, count: u64) {
        self.base = count;
        self.clock = self.clock.map(|c| TickClock::new(now, c.rate()));
    }
    /// The time at which the count will be `ticks` higher than at `now`. `None` when the clock is
    /// stopped or the time cannot be represented.
    pub fn after(&self, now: SimTime, ticks: u64) -> Option<SimTime> {
        let clock = self.clock?;
        clock.edge(clock.ticks_at(now).checked_add(ticks)?).ok()
    }
}
