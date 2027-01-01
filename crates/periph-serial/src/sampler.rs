//! Samples the bits of one frame from the edges of a line.

use crate::timeline::Timeline;
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;

/// Purpose: Receive a frame with one timed event at its end.
/// Rationale: A sample only depends on the level before the next edge. So each edge settles all
/// samples before it, and the event at the end settles the rest.
/// Constraints: An edge at the sample time comes too late for that sample.
/// Requirements: None
/// Plans: None
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Sampler {
    pub time: Timeline,
    pub plan: Plan,
    /// Samples taken, and how many of the current bit were high.
    taken: u16,
    ones: u8,
    /// Bit 0 is the first bit on the line.
    bits: u64,
}

/// Where the samples lie, in ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Plan {
    /// Start of the first bit.
    pub base: u64,
    pub period: u64,
    /// The last sample of a bit, from the start of the bit.
    pub point: u64,
    pub bits: u8,
    /// Three samples on consecutive ticks with a majority vote, instead of one.
    pub median: bool,
}

impl Plan {
    fn votes(&self) -> u16 {
        if self.median { 3 } else { 1 }
    }
    fn total(&self) -> u16 {
        u16::from(self.bits) * self.votes()
    }
    fn tick(&self, sample: u16) -> u64 {
        let (bit, vote) = (sample / self.votes(), sample % self.votes());
        let before_last = u64::from(self.votes() - 1 - vote);
        (self.base + u64::from(bit) * self.period + self.point).saturating_sub(before_last)
    }
}

impl Sampler {
    pub fn new(time: Timeline, plan: Plan) -> Self {
        Sampler {
            time,
            plan,
            taken: 0,
            ones: 0,
            bits: 0,
        }
    }
    /// Takes all samples up to `now`. The line had this level since the last call.
    pub fn advance(&mut self, now: SimTime, level: bool) {
        while !self.complete() {
            match self.time.time(self.plan.tick(self.taken)) {
                Some(at) if at <= now => {}
                _ => return,
            }
            let votes = self.plan.votes();
            self.ones += u8::from(level);
            let bit = self.taken / votes;
            self.taken += 1;
            if self.taken.is_multiple_of(votes) {
                let high = u16::from(self.ones) * 2 > votes;
                self.bits |= u64::from(high) << bit;
                self.ones = 0;
            }
        }
    }
    pub fn complete(&self) -> bool {
        self.taken >= self.plan.total()
    }
    /// Whether the first bit has been sampled high, which makes it no start bit.
    pub fn false_start(&self) -> bool {
        self.taken >= self.plan.votes() && self.bits & 1 != 0
    }
    pub fn end(&self) -> Option<SimTime> {
        let last = self.plan.total().checked_sub(1)?;
        self.time.time(self.plan.tick(last))
    }
    pub fn bits(&self) -> u64 {
        self.bits
    }
}
