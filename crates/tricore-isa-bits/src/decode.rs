use crate::op::*;
use tricore_base::{Operands, sext};

/// Decodes an instruction of this group. A 16-bit instruction is in the low half of `word`.
/// `None` means that the word belongs to another group or to none. Reserved bits must be zero.
pub fn decode(word: u32) -> Option<(Op, Operands)> {
    let bits = |low: u32, count: u32| word >> low & ((1 << count) - 1);
    let mut o = Operands {
        a: bits(8, 4) as u8,
        b: bits(12, 4) as u8,
        c: bits(28, 4) as u8,
        d: bits(24, 4) as u8,
        n: 0,
        pos: bits(23, 5) as u8,
        width: bits(16, 5) as u8,
        imm: 0,
    };
    let op = match word as u8 {
        opcode @ (0x06 | 0x86) => {
            o.imm = sext(bits(12, 4), 4);
            (o.b, o.c, o.d, o.pos, o.width) = (0, o.a, 0, 0, 0);
            let shift = if opcode == 0x06 {
                Shift::Logical
            } else {
                Shift::Arithmetic
            };
            Op::Shift(shift, Count::Short)
        }
        0x0F if bits(16, 4) == 0 => shift_or_count(bits(20, 8), o.b == 0)?,
        0x4B if bits(16, 4) == 0 => two_registers(bits(20, 8), o.b == 0)?,
        // DIV and DIV.U are the only ones with a one in the field of reserved bits.
        0x4B if bits(16, 4) == 1 => match bits(20, 8) {
            0x20 => Op::Divide { signed: true },
            0x21 => Op::Divide { signed: false },
            _ => return None,
        },
        0x6B if bits(16, 4) == 0 => match bits(20, 4) {
            0x0 if o.b == 0 => Op::Pack,
            0x1 => Op::CrcN,
            0xD if o.a == 0 => Op::DivAdjust,
            0xE if o.a == 0 => Op::DivStep { signed: false },
            0xF if o.a == 0 => Op::DivStep { signed: true },
            _ => return None,
        },
        0x8F => {
            o.imm = sext(bits(12, 9), 9);
            match bits(21, 7) {
                0x07 => Op::Shuffle,
                op2 => Op::Shift(shift(op2)?, Count::Const),
            }
        }
        0x17 if bits(16, 5) == 0 => match bits(21, 3) {
            0 => Op::Insert(Value::Reg, Field::Pair),
            op2 @ (2 | 3) if o.b == 0 => extract(op2, Field::Pair),
            4 => Op::ExtractDouble(Field::RegPos),
            _ => return None,
        },
        0x97 if bits(16, 8) == 0 => {
            o.imm = o.b.into();
            Op::Insert(Value::Const, Field::Pair)
        }
        0x37 => field(bits(21, 2), Value::Reg, Field::Const, &mut o)?,
        0xB7 => field(bits(21, 2), Value::Const, Field::Const, &mut o)?,
        0x57 => field(bits(21, 3), Value::Reg, Field::RegPos, &mut o)?,
        0xD7 => field(bits(21, 3), Value::Const, Field::RegPos, &mut o)?,
        0x77 if bits(16, 7) == 0 => Op::ExtractDouble(Field::Const),
        opcode => {
            let op = bit_logic(opcode, bits(21, 2))?;
            (o.pos, o.n) = (bits(16, 5) as u8, bits(23, 5) as u8);
            op
        }
    };
    Some((op, o))
}

fn shift(op2: u32) -> Option<Shift> {
    Some(match op2 {
        0x00 => Shift::Logical,
        0x01 => Shift::Arithmetic,
        0x02 => Shift::Saturating,
        0x40 => Shift::LogicalHalves,
        0x41 => Shift::ArithmeticHalves,
        _ => return None,
    })
}

/// `unary` tells that the field of the second source is zero, as one-source forms require.
fn shift_or_count(op2: u32, unary: bool) -> Option<Op> {
    let op = match op2 {
        0x1B => Unary::LeadingZeros,
        0x1C => Unary::LeadingOnes,
        0x1D => Unary::LeadingSigns,
        0x7C => Unary::LeadingZerosHalves,
        0x7D => Unary::LeadingOnesHalves,
        0x7E => Unary::LeadingSignsHalves,
        _ => return Some(Op::Shift(shift(op2)?, Count::Reg)),
    };
    unary.then_some(Op::Unary(op))
}

fn two_registers(op2: u32, unary: bool) -> Option<Op> {
    Some(match op2 {
        0x01 => Op::Merge,
        0x02 if unary => Op::Unary(Unary::Parity),
        0x03 => Op::Crc32(Crc::WordBig),
        0x06 => Op::Crc32(Crc::Byte),
        0x07 => Op::Crc32(Crc::WordLittle),
        0x08 if unary => Op::Unary(Unary::Unpack),
        0x09 if unary => Op::Unary(Unary::Split),
        0x0A => Op::DivInit(DivInit::WordUnsigned),
        0x1A => Op::DivInit(DivInit::Word),
        0x22 if unary => Op::Unary(Unary::Popcount),
        0x2A => Op::DivInit(DivInit::HalfUnsigned),
        0x3A => Op::DivInit(DivInit::Half),
        0x4A => Op::DivInit(DivInit::ByteUnsigned),
        0x5A => Op::DivInit(DivInit::Byte),
        _ => return None,
    })
}

fn extract(op2: u32, field: Field) -> Op {
    Op::Extract {
        signed: op2 == 2,
        field,
    }
}

/// INSERT, IMASK, EXTR and EXTR.U share their operation codes in four opcodes.
fn field(op2: u32, value: Value, field: Field, o: &mut Operands) -> Option<Op> {
    if value == Value::Const {
        o.imm = o.b.into();
    }
    Some(match op2 {
        0 => Op::Insert(value, field),
        1 if o.a == 0 => Op::Imask(value, field),
        2 | 3 if value == Value::Reg && o.b == 0 => extract(op2, field),
        _ => return None,
    })
}

fn bit_logic(opcode: u8, op2: u32) -> Option<Op> {
    use Gate::*;
    const COMMON: [Gate; 4] = [And, Or, Nor, AndNot];
    const OTHER: [Gate; 4] = [Nand, OrNot, Xnor, Xor];
    let (combine, gates) = match opcode {
        0x87 => (Combine::Set, COMMON),
        0x07 => (Combine::Set, OTHER),
        0x47 => (Combine::And, COMMON),
        0xC7 => (Combine::Or, COMMON),
        0x27 => (Combine::Shift, COMMON),
        0xA7 => (Combine::Shift, OTHER),
        0x67 if op2 < 2 => return Some(Op::InsertBit { invert: op2 == 1 }),
        _ => return None,
    };
    Some(Op::Bit(combine, gates[(op2 & 3) as usize]))
}
