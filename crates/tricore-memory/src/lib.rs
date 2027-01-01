//! Guest addresses, bus transactions and memory. Guest addresses are never host pointers.
#![forbid(unsafe_code)]

mod bus;
mod region;

pub use bus::{Access, Attrs, Bus, BusError, BusErrorKind, BusResponse, MasterId, Width};
pub use region::{Memory, MemoryError, MemoryKind};
