//! Firmware files, symbols, source lines and the GDB remote protocol.
#![forbid(unsafe_code)]

mod boot;
mod elf;
mod firmware;
pub mod gdb;
mod image;
mod lines;
mod records;
mod symbols;

pub use boot::{BootHeader, BootHeaderError};
pub use elf::{Isa, Section, Segment};
pub use firmware::{Firmware, Format};
pub use image::{Block, Image, LoadError, MAX_FILE, MAX_MEMORY};
pub use lines::{Lines, SourceLine};
pub use symbols::{Symbol, SymbolKind, Symbols};
