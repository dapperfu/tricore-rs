//! Flash, CRC engine, memory test and safety units.
#![forbid(unsafe_code)]

pub mod fce;
pub mod flash;
pub mod mtu;
pub mod registers;
pub mod sbcu;
pub mod smu;
pub mod storage;
mod support;
