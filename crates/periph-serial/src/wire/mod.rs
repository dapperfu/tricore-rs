//! Endpoints for the outside world. They know levels and times, and nothing about a device.

mod i2c;
mod spi;
mod uart;

pub use i2c::{I2cAnswer, I2cEndpoint, I2cEvent};
pub use spi::{SpiEndpoint, SpiFormat};
pub use uart::{UartDecoder, UartEncoder};
