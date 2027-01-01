//! Links between the emulator and the host: CAN interfaces, recordings of CAN frames, and a pace
//! that keeps to real time.
//!
//! Purpose: Keep host I/O out of the portable crates. Nothing here runs unless the caller asks.
//! Plans: 35@plans/20270101_023010_examples-gcc-socketcan-dbc.md
#![forbid(unsafe_code)]

mod bridge;
mod pace;
mod record;
mod socket;

pub use bridge::{CanBridge, CanPort, CanStats, HostEvent};
pub use pace::WallClock;
pub use record::{Recorded, replay};
pub use socket::{HostCan, SocketCan};
