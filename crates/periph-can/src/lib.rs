//! MCMCAN, the CAN FD controller of TC3xx, at bit level on its pins. The crate also has the parts
//! for the other side of the wire: frames as bits, a bus with transceivers and a CAN node.
#![forbid(unsafe_code)]

mod confine;
mod crc;
mod decode;
mod engine;
mod frame;
mod mcmcan;
mod pace;
mod participant;
mod state;
mod wire;

pub use confine::{CanError, Confinement};
pub use crc::{crc_fd, crc15};
pub use decode::{Decoder, FdFormat, Step};
pub use engine::{
    Activity, BitEngine, Compensation, EngineConfig, EngineEvent, EngineMode, FdLink, Segments,
};
pub use frame::{CanFormat, CanFrame, MAX_DATA, WireBits, fd_len, stuff};
pub use mcmcan::{Mcmcan, McmcanConfig, NODES};
pub use participant::{Participant, ParticipantConfig, ParticipantEvent};
pub use wire::{CanWire, Transceiver};
