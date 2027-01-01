//! Register and immediate arithmetic, logic, compare and packed arithmetic.
#![forbid(unsafe_code)]

mod decode;
mod execute;
mod math;
mod op;
mod text;

pub use decode::decode;
pub use execute::execute;
pub use op::{Arith, Combine, Cond, Extreme, Form, Kind, Lane, Logic, Op, Range};
pub use text::disassemble;
