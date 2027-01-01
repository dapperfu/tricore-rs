//! Virtual time and the deterministic event queue. No host clock is used.
#![forbid(unsafe_code)]

mod rate;
mod sched;
mod time;

pub use rate::{Rate, TickClock};
pub use sched::{EventKey, Phase, SchedError, Scheduler};
pub use time::{SimTime, TimeOverflow};
