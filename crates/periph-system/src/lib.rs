//! SCU, clocks, watchdogs, STM and PMS.
#![forbid(unsafe_code)]

mod cbs;
mod clocks;
mod counter;
mod device;
mod eru;
mod extclk;
mod pms;
mod regs;
mod scu;
pub mod signal;
mod stm;
mod watchdog;

pub use cbs::Cbs;
pub use device::Device;
pub use pms::Pms;
pub use scu::{Scu, port as scu_port};
pub use stm::Stm;
