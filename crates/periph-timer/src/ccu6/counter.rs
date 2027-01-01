//! Timers T12 and T13: counting, prescaler, run bit and period register.
use crate::clock::{Divider, NEVER};
use serde::{Deserialize, Serialize};

/// What the counter did at the end of a count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Edge aligned: from the period value to zero.
    Wrap,
    /// Center aligned: the highest value, where it turns down.
    Peak,
    /// Center aligned: zero, where it turns up.
    Bottom,
    /// From FFFFh to zero, because the counter was above the period value.
    Overflow,
}

/// One timer.
///
/// Edge aligned it counts 0 to PV, which are PV + 1 clocks. Center aligned it counts from 0 up
/// to PV + 1 and down again, which are 2 * (PV + 1) clocks. The iLLD frequency calculation uses
/// the same lengths. That the peak is at PV + 1 and not two clocks long at PV is from knowledge
/// of the CCU6; the output edges are the same in both cases.
///
/// Assumption: the prescaler starts with the run bit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counter {
    pub value: u32,
    pub down: bool,
    pub center: bool,
    pub running: bool,
    pub single: bool,
    pub period: u32,
    pub period_shadow: u32,
    /// STE1x
    pub transfer: bool,
    /// T1xCLK, and T1xPRE in bit 3.
    clock: u32,
    /// ISCNT1x. Only 0 counts the prescaler clock.
    pub source: u32,
    origin: u64,
    seen: u64,
}

impl Counter {
    /// Module clocks of one count.
    pub fn divider(&self) -> u64 {
        1 << ((self.clock & 7) + if self.clock & 8 != 0 { 8 } else { 0 })
    }
    pub fn clock(&self) -> u32 {
        self.clock
    }
    pub fn set_clock(&mut self, clock: u32, now: u64) {
        if clock != self.clock {
            self.clock = clock;
            self.restart(now);
        }
    }
    pub fn start(&mut self, now: u64) {
        self.running = true;
        self.restart(now);
    }
    fn restart(&mut self, now: u64) {
        self.origin = now;
        self.seen = 0;
    }
    pub fn set_source(&mut self, source: u32, now: u64) {
        if source != self.source {
            self.source = source;
            self.restart(now);
        }
    }
    fn edges(&self) -> Option<Divider> {
        (self.running && self.source == 0).then(|| Divider::every(self.origin, self.divider()))
    }
    /// Counts of the prescaler clock that are not in `value` yet.
    pub fn due(&mut self, now: u64) -> u64 {
        let edges = self.edges().map_or(0, |c| c.edges(now));
        let due = edges.saturating_sub(self.seen);
        self.seen = self.seen.max(edges);
        due
    }
    /// The tick that is `counts` ahead.
    pub fn tick_after(&self, counts: u64) -> u64 {
        self.edges()
            .map_or(NEVER, |c| c.tick_of(self.seen.saturating_add(counts)))
    }
    fn to_turn(&self) -> u32 {
        if self.down && self.value > 0 {
            self.value
        } else if self.value <= self.period {
            self.period + 1 - self.value
        } else {
            0x1_0000u32.saturating_sub(self.value).max(1)
        }
    }
    /// Counts up to the next turn or to the next of `points`.
    pub fn steps(&self, points: impl Iterator<Item = u32>) -> u64 {
        let distance = |p: u32| {
            if self.down && self.value > 0 {
                self.value.checked_sub(p)
            } else {
                p.checked_sub(self.value)
            }
        };
        let match_steps = points.filter_map(distance).filter(|d| *d > 0).min();
        u64::from(match_steps.unwrap_or(u32::MAX).min(self.to_turn()))
    }
    /// Counts on, by not more than `steps` gave.
    pub fn advance(&mut self, counts: u64) -> Option<Turn> {
        let counts = counts.min(0x1_0000) as u32;
        if self.down && self.value > 0 {
            self.value = self.value.saturating_sub(counts);
            return (self.value == 0).then(|| {
                self.down = false;
                Turn::Bottom
            });
        }
        self.down = false;
        let in_period = self.value <= self.period;
        self.value += counts;
        if in_period && self.value > self.period {
            if self.center {
                self.down = true;
                return Some(Turn::Peak);
            }
            self.value = 0;
            return Some(Turn::Wrap);
        }
        (self.value > 0xFFFF).then(|| {
            self.value = 0;
            Turn::Overflow
        })
    }
}
