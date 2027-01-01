//! Elapsed module clock ticks, and fractional dividers of them.
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime, TickClock};
use sim_periph::{Ctx, Token};

/// The only event token of each model here: its next compare match.
pub const WAKE: Token = Token(0);

/// "No further match".
pub const NEVER: u64 = u64::MAX;

/// Ticks of one clock input, continuous across frequency changes and stops, plus the single
/// scheduled wake-up of the model.
///
/// A frequency change drops the fraction of the tick in progress.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Timebase {
    rate: Option<Rate>,
    epoch: SimTime,
    base: u64,
    wake: Option<SimTime>,
}

impl Timebase {
    pub fn set_rate(&mut self, now: SimTime, rate: Option<Rate>) {
        if rate != self.rate {
            self.base = self.tick(now);
            self.epoch = now;
            self.rate = rate;
        }
    }
    pub fn tick(&self, now: SimTime) -> u64 {
        let since = self
            .rate
            .map_or(0, |r| TickClock::new(self.epoch, r).ticks_at(now));
        self.base.saturating_add(since)
    }
    /// `None` while the clock is stopped, or past the time range.
    fn time_of(&self, tick: u64) -> Option<SimTime> {
        TickClock::new(self.epoch, self.rate?)
            .edge(tick.saturating_sub(self.base))
            .ok()
    }
    pub fn wake_consumed(&mut self) {
        self.wake = None;
    }
    /// Moves the wake-up to `tick`. The scheduler is only used when it changes.
    pub fn arm(&mut self, tick: u64, ctx: &mut Ctx) {
        let at = (tick != NEVER)
            .then(|| self.time_of(tick))
            .flatten()
            .map(|t| t.max(ctx.now()));
        if at != self.wake {
            match at {
                Some(at) => ctx.schedule(at, WAKE),
                None => ctx.cancel(WAKE),
            }
            self.wake = at;
        }
    }
}

/// A clock with one edge per `num / den` ticks after `origin`. Edge `k` is at the first tick
/// that is not before its exact time, so a fractional divider has no accumulated error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divider {
    pub origin: u64,
    pub num: u128,
    pub den: u128,
}

impl Divider {
    pub fn every(origin: u64, ticks: u64) -> Self {
        Divider {
            origin,
            num: u128::from(ticks.max(1)),
            den: 1,
        }
    }
    /// Edges in the interval from `origin`, exclusive, to `tick`, inclusive.
    pub fn edges(&self, tick: u64) -> u64 {
        let since = u128::from(tick.saturating_sub(self.origin));
        u64::try_from(since * self.den / self.num).unwrap_or(NEVER)
    }
    /// The tick of an edge.
    pub fn tick_of(&self, edge: u64) -> u64 {
        u64::try_from((u128::from(edge) * self.num).div_ceil(self.den))
            .ok()
            .and_then(|t| t.checked_add(self.origin))
            .unwrap_or(NEVER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fractional_divider_keeps_its_average() {
        // 5 edges in 16 ticks: 3.2, 6.4, 9.6, 12.8, 16.0, each moved up to the next tick.
        let d = Divider {
            origin: 100,
            num: 16,
            den: 5,
        };
        let edges: Vec<u64> = (1..=5).map(|k| d.tick_of(k)).collect();
        assert_eq!(edges, [104, 107, 110, 113, 116]);
        for (k, t) in edges.iter().enumerate() {
            assert_eq!(d.edges(*t), k as u64 + 1);
            assert_eq!(d.edges(t - 1), k as u64);
        }
    }
}
