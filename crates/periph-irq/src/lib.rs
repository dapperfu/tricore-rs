//! Interrupt router and DMA.
//!
//! The device connects them: `Effect::Service` of any model becomes [`Router::request`] with the
//! SRC index, and a CPU that enters an interrupt calls [`Router::acknowledge`].
#![forbid(unsafe_code)]

mod reg;
mod router;

pub use router::{Router, RouterConfig, SRC_OFFSET};
