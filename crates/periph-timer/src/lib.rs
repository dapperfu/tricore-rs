//! Timer modules: GTM, CCU6 and GPT12.
//!
//! All counters are computed from elapsed time. A model schedules one wake-up, for its next
//! compare match, and nothing while no counter runs.
#![forbid(unsafe_code)]

pub mod ccu6;
mod clock;
pub mod gpt12;
pub mod gtm;
mod kernel;
mod regs;

pub use ccu6::{Ccu6, Ccu6Unit};
pub use gpt12::Gpt12;
pub use gtm::{Gtm, GtmDevice};
