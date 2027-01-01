//! Firmware files, symbols, source lines and the GDB remote protocol.
#![forbid(unsafe_code)]

mod boot;
mod image;
mod records;

pub use boot::{BootHeader, BootHeaderError};
pub use image::{Block, Image, LoadError, MAX_FILE, MAX_MEMORY};
