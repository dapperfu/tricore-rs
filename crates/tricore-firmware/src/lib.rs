//! Test firmware in assembler, linked to ELF files.
#![forbid(unsafe_code)]

pub mod elf;
mod error;
mod layout;
mod link;
mod reloc;
mod write;

pub use error::LinkError;
pub use layout::{Layout, Region, Rule, TC37X};
pub use link::link;
