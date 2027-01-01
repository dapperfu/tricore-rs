//! The contract between peripheral models and the device. A model knows its registers, signals
//! and service requests. It does not know its base address, its pads or the core.
#![forbid(unsafe_code)]

mod contract;

pub use contract::{
    Capability, CapabilityStatus, Clock, Ctx, Effect, IrqLine, Peripheral, Port, Requester,
    ResetKind, StateError, Token,
};
