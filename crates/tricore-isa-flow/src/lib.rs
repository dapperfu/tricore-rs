//! Branches, calls, context save areas and system instructions.
//!
//! Capability: the complete group of TC1.6.2. Operations, privilege and encodings follow volume 2
//! of its architecture manual, pages 1-17, 2-16 to 2-24 and the instruction pages in chapter 3.1.
//! The encodings were also checked against the GNU assembler and disassembler as a black box.
//! Entry to traps and interrupts and the core registers belong to volume 1, which is not
//! available. These points wait for it:
//! - DEBUG depends on DBGSR.DE only, and SWEVT is not evaluated.
//! - In call trace mode (PSW.CDC = 1111110) RET does not raise CDU. Volume 2, page 1-9, exempts
//!   only 1111111, but does not say how a count without bits underflows.
//! - COMPAT.RM set means that RET restores PSW.RM. Volume 2 has only the other case.
//! - TRAPV and TRAPSV return to themselves. Volume 2 gives a return address only for SYSCALL.
//! - JLI with A11 jumps to the old value of A11. The operation on page 3-138 writes A11 first.
#![forbid(unsafe_code)]

pub mod context;
mod csfr;
mod decode;
mod execute;
mod text;

use serde::{Deserialize, Serialize};
use tricore_base::{Env, Flow, Operands, Regs, Trap};

/// Condition of a compare and jump.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cond {
    Eq,
    Ne,
    Ge,
    GeU,
    Lt,
    LtU,
    /// JNEI: not equal, then increment.
    NeInc,
    /// JNED: not equal, then decrement.
    NeDec,
}

impl Cond {
    /// The constant is extended with zeros.
    const fn unsigned(self) -> bool {
        matches!(self, Cond::GeU | Cond::LtU)
    }
}

/// Operations of this group, independent of the instruction format.
///
/// Relative branches have the displacement in bytes in `imm`, absolute ones the address. The
/// register is in `a`, and a second one in `b`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op {
    J,
    Ja,
    Ji,
    Jl,
    Jla,
    Jli,
    /// D[a] against D[b].
    Jump(Cond),
    /// D[a] against the 4-bit constant in `b`, which is not extended yet.
    JumpConst(Cond),
    JzD,
    JnzD,
    Jgez,
    Jgtz,
    Jlez,
    Jltz,
    /// Bit `pos` of D[a].
    JzT,
    JnzT,
    JeqA,
    JneA,
    JzA,
    JnzA,
    /// Counter in A[a].
    Loop,
    Loopu,
    Call,
    Calla,
    Calli,
    Fcall,
    Fcalla,
    Fcalli,
    Ret,
    Fret,
    Rfe,
    Rfm,
    /// New priority in `imm`.
    Bisr,
    Svlcx,
    Rslcx,
    /// Trap number in `imm`.
    Syscall,
    Trapv,
    Trapsv,
    Debug,
    Nop,
    Isync,
    Dsync,
    Enable,
    Disable,
    /// DISABLE D[a].
    DisableD,
    Restore,
    /// Offset in `imm`, destination D[c].
    Mfcr,
    /// Offset in `imm`, source D[a].
    Mtcr,
    Wait,
    Rstv,
}

/// Decodes an instruction of this group. A 16-bit instruction is in the low half of `word`.
/// `None` means that the word belongs to another group or to none.
pub fn decode(word: u32) -> Option<(Op, Operands)> {
    decode::decode(word)
}

/// Purpose: Execute one operation. `len` is the instruction length in bytes.
/// Constraints: After a hardware trap no register has changed.
/// Requirements: None
/// Plans: 70@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: TC1.6.2 architecture manual volume 2, chapter 3.1, and the note of this crate
#[inline(always)]
pub fn execute<E: Env + ?Sized>(
    op: Op,
    o: &Operands,
    len: u32,
    regs: &mut Regs,
    env: &mut E,
) -> Result<Flow, Trap> {
    execute::execute(op, o, len, regs, env)
}

/// Assembler text, as `objdump` prints it, with absolute branch targets. Special registers
/// have the names of the device header.
pub fn disassemble(op: Op, o: &Operands, pc: u32) -> String {
    text::disassemble(op, o, pc)
}
