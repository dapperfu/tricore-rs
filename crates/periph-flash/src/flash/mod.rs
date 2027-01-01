//! The data memory unit with the flash command interpreter, and the flash interfaces.
mod array;
mod command;
mod dmu;
mod pfi;
mod table;

pub use array::*;
pub use dmu::{DataError, Dmu, FlashFault};
pub use pfi::{Pfi, PfiError};
