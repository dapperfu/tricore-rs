//! Endpoints for the outside world. They know levels and times, and nothing about a device.

mod spi;
mod uart;

pub use spi::{SpiEndpoint, SpiFormat};
pub use uart::{UartDecoder, UartEncoder};
