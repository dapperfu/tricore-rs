//! ASCLIN, QSPI and I2C at pin level, and decoders and encoders for the other end of the wires.

#![forbid(unsafe_code)]

mod asclin;
mod bpi;
mod character;
mod fifo;
mod i2c;
mod qspi;
mod regs;
mod sampler;
mod timeline;
mod wave;
pub mod wire;

pub use asclin::Asclin;
pub use character::{Character, CharacterFormat, Parity};
pub use i2c::I2c;
pub use qspi::Qspi;
