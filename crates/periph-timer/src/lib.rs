//! Timer modules: GTM, CCU6 and GPT12.
//!
//! All counters are computed from elapsed time. A model schedules one wake-up, for its next
//! compare match, and nothing while no counter runs.
#![forbid(unsafe_code)]

mod clock;
pub mod gtm;
mod kernel;
mod regs;

pub use gtm::{Gtm, GtmDevice};
