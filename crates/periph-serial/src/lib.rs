//! ASCLIN and QSPI at pin level, and decoders and encoders for the other end of the wires.

#![forbid(unsafe_code)]

mod asclin;
mod bpi;
mod character;
mod fifo;
mod qspi;
mod regs;
mod sampler;
mod timeline;
mod wave;
pub mod wire;

pub use asclin::Asclin;
pub use character::{Character, CharacterFormat, Parity};
pub use qspi::Qspi;
