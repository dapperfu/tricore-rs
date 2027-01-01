//! Silicon pads and pin multiplexing, between peripheral signals and nets.
//!
//! [`PadBank`] holds the pads and the input and output multiplexers of one device. It knows
//! nothing about nets or registers: the device translates register fields to [`PadConfig`] and
//! [`InputSelect`]. [`Fabric`] connects the banks of all devices to one net graph and settles
//! every change before it returns.
//!
//! A pad delays by asking for a [`PadEvent::Wake`]. The caller schedules it and calls `wake` at
//! that time. A wake that is no longer needed has no effect, so none has to be cancelled.
#![forbid(unsafe_code)]

mod bank;
mod config;
mod fabric;
mod pad;

pub use bank::{PadBank, PadError, PadEvent, PadStatus, Selector};
pub use config::{
    DriveReason, DriverMode, InputDef, InputId, InputSelect, InputSource, OutputSource, PadConfig,
    PadDef, PadElectrical, PadId, PadKind, Pull, SignalId, UnresolvedPolicy,
};
pub use fabric::{BankId, Fabric, FabricUpdate};
