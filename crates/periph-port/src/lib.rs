//! Port modules, the owners of the pads.
//!
//! [`PortModule`] is the register model of one port. [`PortDef::new`] knows the registers of each
//! port of the supported devices. [`build_bank`] makes the pads from a list of [`PadSpec`].
//!
//! The device connects the three: it applies [`sim_periph::Effect::ConfigurePad`] to the pad
//! `P<port>.<pin>`, puts the GPIO data on source 0 of that pad, and returns the level of the pad
//! with [`sim_periph::Peripheral::input`].
#![forbid(unsafe_code)]

mod decode;
mod def;
mod map;
mod pads;
mod port;

pub use decode::{LEVEL_GRADE_4, SELECT_CONTROLLER, pad_config};
pub use def::{Controller, Family, LvdsControl, LvdsKind, PortDef};
pub use pads::{
    BuildError, Driver, PadSource, PadSpec, PadType, build_bank, electrical, port_pin, set_supply,
};
pub use port::{PortModule, sink};
