use crate::op::{Acc, Form, Halves, Op, Part, Source};
use tricore_base::{Operands, sext};

const fn field(word: u32, low: u32) -> u8 {
    (word >> low & 15) as u8
}

/// The register fields that all 32-bit formats of this group share.
const fn registers(word: u32) -> Operands {
    Operands {
        a: field(word, 8),
        b: field(word, 12),
        c: field(word, 28),
        d: field(word, 24),
        n: 0,
        pos: 0,
        width: 0,
        imm: 0,
    }
}

/// Purpose: Decodes the multiply family from its opcode byte and secondary opcode.
/// Rationale: The secondary opcodes are regular, so their bits select the stages directly.
/// Constraints: Words with a reserved secondary opcode give `None`. A reserved shift or an odd
/// extended register still decodes, because objdump shows it, and execution rejects it.
/// Requirements: None
/// Plans: 68@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: llvm-tricore/lib/Target/TriCore/TriCoreInstrInfo.td, checked with objdump
pub fn decode(word: u32) -> Option<(Op, Operands)> {
    match word as u8 {
        0x03 => integer_registers(word, Acc::Add),
        0x13 => integer_immediate(word, Acc::Add),
        0x23 => integer_registers(word, Acc::Sub),
        0x33 => integer_immediate(word, Acc::Sub),
        0x43 => fraction(word, Acc::Add),
        0x53 => integer_immediate(word, Acc::Load),
        0x63 => fraction(word, Acc::Sub),
        0x73 => integer_registers(word, Acc::Load),
        0x83 => packed(word, Acc::Add),
        0x93 => fraction(word, Acc::Load),
        0xA3 => packed(word, Acc::Sub),
        0xB3 => packed(word, Acc::Load),
        0xC3 => packed(word, Acc::AddSub),
        0xE2 => Some(short(word)),
        0xE3 => packed(word, Acc::SubAdd),
        _ => None,
    }
}

/// MUL has no accumulator operand. Its field belongs to the secondary opcode and is zero.
const fn has_valid_accumulator_field(word: u32, acc: Acc) -> bool {
    !matches!(acc, Acc::Load) || field(word, 24) == 0
}

/// SRR format.
fn short(word: u32) -> (Op, Operands) {
    let op = Op::Integer {
        acc: Acc::Load,
        source: Source::Short,
        signed: true,
        wide: false,
        saturate: false,
    };
    let a = field(word, 8);
    let operands = Operands {
        a,
        b: field(word, 12),
        c: a,
        ..Operands::default()
    };
    (op, operands)
}

/// The three bits are saturate, wide and signed, as the immediate formats encode them.
/// A wide product cannot overflow, so MULS has no wide form.
fn integer(code: u32, acc: Acc, source: Source) -> Option<Op> {
    let limit = if acc == Acc::Load { 5 } else { 7 };
    (1..=limit).contains(&code).then_some(Op::Integer {
        acc,
        source,
        signed: code & 1 != 0,
        wide: code & 2 != 0,
        saturate: code & 4 != 0,
    })
}

/// RR2 and RRR2 formats.
fn integer_registers(word: u32, acc: Acc) -> Option<(Op, Operands)> {
    let code = match word >> 16 & 0xFF {
        0x0A => 1,
        0x68 => 2,
        0x6A => 3,
        0x88 => 4,
        0x8A => 5,
        0xE8 => 6,
        0xEA => 7,
        _ => return None,
    };
    let op = integer(code, acc, Source::Register)?;
    has_valid_accumulator_field(word, acc).then(|| (op, registers(word)))
}

/// RC and RCR formats.
fn integer_immediate(word: u32, acc: Acc) -> Option<(Op, Operands)> {
    let code = word >> 21 & 7;
    let op = integer(code, acc, Source::Immediate)?;
    let constant = word >> 12 & 0x1FF;
    let operands = Operands {
        b: 0,
        imm: if code & 1 != 0 {
            sext(constant, 9)
        } else {
            constant as i32
        },
        ..registers(word)
    };
    has_valid_accumulator_field(word, acc).then_some((op, operands))
}

/// Operands of the RR1 and RRR1 formats.
const fn shifted(word: u32) -> Operands {
    let mut operands = registers(word);
    operands.n = (word >> 16 & 3) as u8;
    operands
}

/// Q formats: bit 5 of the secondary opcode saturates and bits 4 and 3 select a wide result.
fn fraction(word: u32, acc: Acc) -> Option<(Op, Operands)> {
    use Part::{Lower, Upper, Word};
    let code = word >> 18 & 0x3F;
    let saturate = code & 0x20 != 0;
    let (parts, wide, round) = match code & 0x1F {
        0x00 => ((Word, Upper), false, false),
        0x01 => ((Word, Lower), false, false),
        0x02 => ((Word, Word), false, false),
        0x04 => ((Upper, Upper), false, false),
        0x05 => ((Lower, Lower), false, false),
        0x06 => ((Upper, Upper), false, true),
        0x07 => ((Lower, Lower), false, true),
        0x18 => ((Word, Upper), true, false),
        0x19 => ((Word, Lower), true, false),
        0x1B => ((Word, Word), true, false),
        0x1C if acc != Acc::Load => ((Upper, Upper), true, false),
        0x1D if acc != Acc::Load => ((Lower, Lower), true, false),
        // MADDR.H and MSUBR.H with an extended accumulator share this opcode byte.
        0x1E if acc != Acc::Load => {
            let op = Op::Packed {
                acc,
                halves: Halves::Ul,
                form: Form::RoundedWide,
                saturate,
            };
            return Some((op, shifted(word)));
        }
        _ => return None,
    };
    if acc == Acc::Load && saturate {
        return None;
    }
    let op = Op::Fraction {
        acc,
        parts,
        wide,
        round,
        saturate,
    };
    has_valid_accumulator_field(word, acc).then(|| (op, shifted(word)))
}

/// Packed formats: bit 5 of the secondary opcode saturates and bits 1 and 0 select the halves.
fn packed(word: u32, acc: Acc) -> Option<(Op, Operands)> {
    let code = word >> 18 & 0x3F;
    let saturate = code & 0x20 != 0;
    let form = match code & 0x1C {
        0x0C => Form::Rounded,
        0x18 => Form::Words,
        0x1C => Form::Merged,
        _ => return None,
    };
    if acc == Acc::Load && saturate && form != Form::Merged {
        return None;
    }
    let halves = match code & 3 {
        0 => Halves::Ul,
        1 => Halves::Lu,
        2 => Halves::Ll,
        _ => Halves::Uu,
    };
    let op = Op::Packed {
        acc,
        halves,
        form,
        saturate,
    };
    has_valid_accumulator_field(word, acc).then(|| (op, shifted(word)))
}
