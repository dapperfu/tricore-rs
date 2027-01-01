//! Load, store, address arithmetic, atomic and cache operations.
#![forbid(unsafe_code)]

mod address;
mod decode;
mod disasm;
mod execute;
mod op;

pub use decode::decode;
pub use disasm::disassemble;
pub use execute::{execute, load, store};
pub use op::{Atomic, Cache, Context, Data, Mode, Op};
