//! Branches, calls, context save areas and system instructions.
#![forbid(unsafe_code)]

pub mod context;

use serde::{Deserialize, Serialize};
use tricore_base::{Env, Flow, Operands, Regs, Trap};

/// Operations of this group, independent of the instruction format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op {}

/// Decodes an instruction of this group. A 16-bit instruction is in the low half of `word`.
/// `None` means that the word belongs to another group or to none.
pub fn decode(_word: u32) -> Option<(Op, Operands)> {
    None
}

/// Executes one operation. `len` is the instruction length in bytes.
pub fn execute<E: Env + ?Sized>(
    op: Op,
    _o: &Operands,
    _len: u32,
    _regs: &mut Regs,
    _env: &mut E,
) -> Result<Flow, Trap> {
    match op {}
}

/// Assembler text, as `objdump` prints it, with absolute branch targets.
pub fn disassemble(op: Op, _o: &Operands, _pc: u32) -> String {
    match op {}
}
