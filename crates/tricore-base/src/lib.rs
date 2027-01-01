//! Register state and execution environment shared by the instruction groups.
#![forbid(unsafe_code)]

mod env;
mod regs;

pub use env::{Env, Flow, Operands, Trap, TrapClass, sext};
pub use regs::{Icr, Psw, Regs};
