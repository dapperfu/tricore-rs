//! One TriCore CPU: fetch, traps, interrupts, core registers and protection.
//!
//! A device creates a [`Core`], calls [`Core::step`] with its bus, and connects the router, the
//! ENDINIT outputs of the watchdogs and the memory-mapped registers.
#![forbid(unsafe_code)]

mod cache;
mod config;
mod core;
mod csfr;
mod env;
mod protection;
mod quick;
mod sfr;
mod system;
mod timing;

pub use config::{CoreConfig, Window};
pub use core::{Advance, Core, CoreStateError, Event, Paced, Step};
pub use csfr::{offset_of, registers};
