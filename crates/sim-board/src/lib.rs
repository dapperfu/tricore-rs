//! A board: device, nets and components.
#![forbid(unsafe_code)]

pub mod quantity;
mod vcd;
mod wave;

pub use vcd::to_vcd;
pub use wave::{Level, Periods, Trace, Wave};
