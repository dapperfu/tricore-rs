//! Firmware files, symbols, source lines and the GDB remote protocol.
#![forbid(unsafe_code)]

mod image;

pub use image::{Block, Image, LoadError, MAX_FILE, MAX_MEMORY};
