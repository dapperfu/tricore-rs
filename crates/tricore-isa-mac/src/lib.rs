//! Multiply and multiply-accumulate.
#![forbid(unsafe_code)]

mod decode;
mod disassemble;
mod execute;
mod op;

pub use decode::decode;
pub use disassemble::disassemble;
pub use execute::execute;
pub use op::{Acc, Form, Halves, Op, Part, Source};
