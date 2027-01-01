use serde::{Deserialize, Serialize};
use std::fmt;

/// Virtual time in integer picoseconds since power-on. The range is about 213 days.
///
/// Purpose: One timebase for every simulated component.
/// Reference: e200-rs requirements TIME-002, TIME-001, DATA-005
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct SimTime(pub u64);

/// Virtual time left the representable range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeOverflow;

impl fmt::Display for TimeOverflow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("virtual time exceeds the 64-bit picosecond range")
    }
}
impl std::error::Error for TimeOverflow {}

impl SimTime {
    pub const ZERO: SimTime = SimTime(0);
    pub const MAX: SimTime = SimTime(u64::MAX);

    pub const fn from_ps(ps: u64) -> Self {
        SimTime(ps)
    }
    pub const fn from_ns(ns: u64) -> Option<Self> {
        match ns.checked_mul(1_000) {
            Some(v) => Some(SimTime(v)),
            None => None,
        }
    }
    pub const fn from_us(us: u64) -> Option<Self> {
        match us.checked_mul(1_000_000) {
            Some(v) => Some(SimTime(v)),
            None => None,
        }
    }
    pub const fn from_ms(ms: u64) -> Option<Self> {
        match ms.checked_mul(1_000_000_000) {
            Some(v) => Some(SimTime(v)),
            None => None,
        }
    }
    pub const fn as_ps(self) -> u64 {
        self.0
    }
    /// Adds a duration in picoseconds, reporting overflow instead of wrapping.
    pub fn after(self, ps: u64) -> Result<Self, TimeOverflow> {
        self.0.checked_add(ps).map(SimTime).ok_or(TimeOverflow)
    }
    /// Picoseconds since `earlier`, or `None` when `earlier` is later than `self`.
    pub fn since(self, earlier: SimTime) -> Option<u64> {
        self.0.checked_sub(earlier.0)
    }
}

impl fmt::Display for SimTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ps", self.0)
    }
}
