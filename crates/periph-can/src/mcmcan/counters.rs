//! Timestamp and timeout counters, computed from the cycle count instead of counted.

use serde::{Deserialize, Serialize};

const WRAP: u64 = 1 << 16;

/// TSCV. It counts while `since` is set.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timestamp {
    since: Option<u64>,
    /// Cycles of one count.
    period: u64,
    offset: u64,
}

impl Timestamp {
    pub fn start(&mut self, now: u64, period: u64) {
        self.period = period.max(1);
        self.since = Some(now);
    }
    pub fn stop(&mut self, now: u64) {
        self.offset = self.value(now).into();
        self.since = None;
    }
    pub fn clear(&mut self, now: u64) {
        self.offset = 0;
        self.since = self.since.map(|_| now);
    }
    pub fn value(&self, now: u64) -> u16 {
        let counted = self
            .since
            .map_or(0, |s| now.saturating_sub(s) / self.period.max(1));
        (self.offset.wrapping_add(counted) % WRAP) as u16
    }
    /// Cycle of the next wrap to zero.
    pub fn next_wrap(&self) -> Option<u64> {
        let since = self.since?;
        since.checked_add((WRAP - self.offset % WRAP).checked_mul(self.period)?)
    }
    /// Moves the origin to a wrap that was handled.
    pub fn wrapped(&mut self, at: u64) {
        self.offset = 0;
        self.since = Some(at);
    }
}

/// TOCV, which counts down from a preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timeout {
    since: Option<u64>,
    period: u64,
    from: u32,
}

impl Default for Timeout {
    fn default() -> Self {
        Timeout {
            since: None,
            period: 1,
            from: 0xFFFF,
        }
    }
}

impl Timeout {
    pub fn preset(&mut self, top: u32) {
        self.from = top;
        self.since = None;
    }
    pub fn start(&mut self, now: u64, period: u64) {
        self.period = period.max(1);
        self.since = Some(now);
    }
    pub fn stop(&mut self, now: u64) {
        self.from = self.value(now);
        self.since = None;
    }
    pub fn is_running(&self) -> bool {
        self.since.is_some()
    }
    pub fn value(&self, now: u64) -> u32 {
        let counted = self
            .since
            .map_or(0, |s| now.saturating_sub(s) / self.period);
        self.from
            .saturating_sub(u32::try_from(counted).unwrap_or(u32::MAX))
    }
    /// Cycle in which the counter reaches zero.
    pub fn expiry(&self) -> Option<u64> {
        // A preset of zero would expire at once and forever, so it takes one count.
        let counts = u64::from(self.from.max(1));
        self.since?.checked_add(counts.checked_mul(self.period)?)
    }
}
