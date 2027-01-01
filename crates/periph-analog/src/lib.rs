//! EVADC, the versatile analog-to-digital converter of the TC3xx.
//!
//! The register layout follows the iLLD header IfxEvadc_regdef.h, the behavior the iLLD driver,
//! the KIT_TC375_LK and TC377 examples and the device appendices of the User's Manual. The family
//! manual, which describes the function in full, is not available locally. What it would have to
//! answer is listed in the module documents and in the capability notes.
#![forbid(unsafe_code)]

mod bits;
mod capability;
mod config;
mod convctrl;
pub mod dts;
mod emux;
mod engine;
mod evadc;
mod fast;
mod group;
pub mod names;
mod queue;
mod registers;
mod results;
mod timing;

pub use config::{EvadcConfig, GroupConfig};
pub use convctrl::Convctrl;
pub use dts::Dts;
pub use evadc::Evadc;
