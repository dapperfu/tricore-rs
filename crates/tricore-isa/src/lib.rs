//! Decoder, executor and disassembler over all instruction groups.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use tricore_base::{Env, Flow, Operands, Regs, Trap};
use tricore_isa_alu as alu;
use tricore_isa_bits as bits;
use tricore_isa_flow as flow;
use tricore_isa_fpu as fpu;
use tricore_isa_mac as mac;
use tricore_isa_mem as mem;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op {
    Alu(alu::Op),
    Bits(bits::Op),
    Mac(mac::Op),
    Mem(mem::Op),
    Flow(flow::Op),
    Fpu(fpu::Op),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Insn {
    pub op: Op,
    pub operands: Operands,
    /// 2 or 4 bytes.
    pub len: u8,
}

/// Bit 0 of the opcode is the length: clear for 16-bit, set for 32-bit.
pub const fn length(word: u32) -> u8 {
    if word & 1 == 0 { 2 } else { 4 }
}

/// Decodes one instruction. The groups do not overlap, so their order does not matter.
pub fn decode(word: u32) -> Option<Insn> {
    let len = length(word);
    let word = if len == 2 { word & 0xFFFF } else { word };
    let pack = |op, operands| Insn { op, operands, len };
    if let Some((op, o)) = mem::decode(word) {
        return Some(pack(Op::Mem(op), o));
    }
    if let Some((op, o)) = alu::decode(word) {
        return Some(pack(Op::Alu(op), o));
    }
    if let Some((op, o)) = flow::decode(word) {
        return Some(pack(Op::Flow(op), o));
    }
    if let Some((op, o)) = bits::decode(word) {
        return Some(pack(Op::Bits(op), o));
    }
    if let Some((op, o)) = mac::decode(word) {
        return Some(pack(Op::Mac(op), o));
    }
    fpu::decode(word).map(|(op, o)| pack(Op::Fpu(op), o))
}

pub fn execute<E: Env + ?Sized>(insn: &Insn, regs: &mut Regs, env: &mut E) -> Result<Flow, Trap> {
    let (o, len) = (&insn.operands, u32::from(insn.len));
    match insn.op {
        Op::Alu(op) => alu::execute(op, o, len, regs, env),
        Op::Bits(op) => bits::execute(op, o, len, regs, env),
        Op::Mac(op) => mac::execute(op, o, len, regs, env),
        Op::Mem(op) => mem::execute(op, o, len, regs, env),
        Op::Flow(op) => flow::execute(op, o, len, regs, env),
        Op::Fpu(op) => fpu::execute(op, o, len, regs, env),
    }
}

pub fn disassemble(insn: &Insn, pc: u32) -> String {
    let o = &insn.operands;
    match insn.op {
        Op::Alu(op) => alu::disassemble(op, o, pc),
        Op::Bits(op) => bits::disassemble(op, o, pc),
        Op::Mac(op) => mac::disassemble(op, o, pc),
        Op::Mem(op) => mem::disassemble(op, o, pc),
        Op::Flow(op) => flow::disassemble(op, o, pc),
        Op::Fpu(op) => fpu::disassemble(op, o, pc),
    }
}
