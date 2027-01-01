//! Interrupt router and DMA.
//!
//! The device connects them: `Effect::Service` of any model becomes [`Router::request`] with the
//! SRC index, a CPU that enters an interrupt calls [`Router::acknowledge`], and the router's
//! `Effect::Trigger` goes to `trigger` of [`Dma`] with the source number as the channel.
#![forbid(unsafe_code)]

mod dma;
mod reg;
mod router;

pub use dma::{Dma, DmaConfig, MOVE_CYCLES, TIMESTAMP_DIVIDER};
pub use router::{Router, RouterConfig, SRC_OFFSET};
