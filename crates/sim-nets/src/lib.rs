//! Electrical signal values and net resolution.
//!
//! # Limits of the electrical model
//!
//! This is a discrete model, not a circuit simulator (PAD-032). A net has one resolved value at
//! an instant. There is no current, impedance, capacitance, rise time or supply coupling.
//! Three strengths exist: strong for outputs and sources, resistor for resistors outside the
//! chip, weak for the pulls inside the pads. Opposing drivers of one strength are contention, not
//! a voltage divider, and a source behind a resistor keeps its full voltage. A link has no
//! resistance. Slew rate and drive current are not represented.
//!
//! Reference: e200-rs requirements PAD-032
#![forbid(unsafe_code)]

mod graph;
mod resolve;
mod signal;

pub use graph::{
    Change, Condition, Driver, EndpointId, Fault, FaultId, LinkId, NetError, NetGraph, NetId, Node,
    Report, Update,
};
pub use resolve::{NetState, NetValue, Rails, Thresholds, resolve};
pub use signal::{Drive, Level, Logic, PULL_OHMS, Strength};
