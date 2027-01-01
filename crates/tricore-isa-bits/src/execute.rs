use crate::op::*;
use crate::{crc, divide, field, float, scan, shift};
use tricore_base::{Env, Flow, Operands, Regs, Trap};

/// Executes one operation. `len` is the instruction length in bytes.
///
/// An odd register for a pair is an invalid operand. A bit field whose result the architecture
/// leaves undefined is reported as unsupported.
#[inline(always)]
pub fn execute<E: Env + ?Sized>(
    op: Op,
    o: &Operands,
    _len: u32,
    regs: &mut Regs,
    _env: &mut E,
) -> Result<Flow, Trap> {
    let (a, b) = (data(regs, o.a), data(regs, o.b));
    match op {
        Op::Shift(kind, count) => {
            let count = match count {
                Count::Reg => b,
                Count::Const | Count::Short => o.imm as u32,
            };
            let result = shift_word(kind, a, count, regs);
            set(regs, o.c, result);
        }
        Op::Shuffle => set(regs, o.c, shift::shuffle(a, o.imm as u32)),
        Op::Extract { signed, field } => {
            let (pos, width) = bounds(field, o, regs)?;
            let result = if signed {
                field::extract_signed(a, pos, width)
            } else {
                field::extract_unsigned(a, pos, width)
            };
            set(regs, o.c, defined(result, pos, width)?);
        }
        Op::Insert(value, field) => {
            let (pos, width) = bounds(field, o, regs)?;
            let result = field::insert(a, source(value, o, regs), pos, width);
            set(regs, o.c, defined(result, pos, width)?);
        }
        Op::Imask(value, field) => {
            let (pos, width) = bounds(field, o, regs)?;
            let result = field::imask(source(value, o, regs), pos, width);
            set_pair(regs, o.c, defined(result, pos, width)?)?;
        }
        Op::ExtractDouble(field) => {
            let pos = match field {
                Field::Const => o.pos.into(),
                // A position above 31 is undefined (page 3-85), but iLLD rotates right by a
                // negated count in D[d] and relies on the low 5 bits.
                Field::RegPos | Field::Pair => data(regs, o.d),
            };
            set(regs, o.c, field::extract_double(a, b, pos));
        }
        Op::Bit(combine, gate) => {
            let output = u32::from(evaluate(gate, bit(a, o.pos), bit(b, o.n)));
            let old = data(regs, o.c);
            let result = match combine {
                Combine::Set => output,
                Combine::And => old & (output | !1),
                Combine::Or => old | output,
                Combine::Shift => old << 1 | output,
            };
            set(regs, o.c, result);
        }
        Op::InsertBit { invert } => {
            let mask = 1 << (o.pos & 31);
            let on = bit(b, o.n) != invert;
            set(regs, o.c, if on { a | mask } else { a & !mask });
        }
        Op::Unary(unary) => execute_unary(unary, a, o.c, regs)?,
        Op::Merge => set(regs, o.c, scan::merge(a, b)),
        Op::Crc32(kind) => {
            let result = match kind {
                Crc::Byte => crc::crc32(b, &[a as u8]),
                Crc::WordBig => crc::crc32(b, &a.to_be_bytes()),
                Crc::WordLittle => crc::crc32(b, &a.to_le_bytes()),
            };
            set(regs, o.c, result);
        }
        Op::CrcN => {
            let result = crc::crcn(data(regs, o.d), a, b);
            set(regs, o.c, result);
        }
        Op::DivInit(kind) => set_quotient(regs, o.c, divide::init(kind, a, b))?,
        Op::Divide { signed: true } => set_quotient(regs, o.c, divide::signed(a, b))?,
        Op::Divide { signed: false } => set_quotient(regs, o.c, divide::unsigned(a, b))?,
        Op::DivStep { signed } => {
            let value = pair(regs, o.d)?;
            let result = if signed {
                divide::step_signed(value, b)
            } else {
                divide::step_unsigned(value, b)
            };
            set_pair(regs, o.c, result)?;
        }
        Op::DivAdjust => {
            let result = divide::adjust(pair(regs, o.d)?, b);
            set_pair(regs, o.c, result)?;
        }
        Op::Pack => {
            let result = float::pack(pair(regs, o.d)?, a, regs.psw.c());
            set(regs, o.c, result);
        }
    }
    Ok(Flow::Next)
}

/// SHA sets C, V and AV; SHAS keeps C. The logical and halfword shifts keep all flags.
fn shift_word(kind: Shift, value: u32, count: u32, regs: &mut Regs) -> u32 {
    match kind {
        Shift::Logical => shift::logical(value, count),
        Shift::LogicalHalves => shift::logical_halves(value, count),
        Shift::ArithmeticHalves => shift::arithmetic_halves(value, count),
        Shift::Arithmetic => {
            let result = shift::arithmetic(value, count);
            regs.psw.set_c(result.carry);
            regs.psw
                .set_overflow(result.overflow(), result.advanced_overflow());
            result.exact as u32
        }
        Shift::Saturating => {
            let result = shift::arithmetic(value, count);
            regs.psw
                .set_overflow(result.overflow(), result.advanced_overflow());
            result.saturated()
        }
    }
}

fn execute_unary(op: Unary, a: u32, c: u8, regs: &mut Regs) -> Result<(), Trap> {
    let result = match op {
        Unary::LeadingZeros => a.leading_zeros(),
        Unary::LeadingOnes => a.leading_ones(),
        Unary::LeadingSigns => scan::leading_signs(a),
        Unary::LeadingZerosHalves => shift::halves(a, |h| h.leading_zeros() as u16),
        Unary::LeadingOnesHalves => shift::halves(a, |h| h.leading_ones() as u16),
        Unary::LeadingSignsHalves => shift::halves(a, scan::leading_signs_half),
        Unary::Parity => scan::parity(a),
        Unary::Popcount => a.count_ones(),
        Unary::Split => return set_pair(regs, c, scan::split(a)),
        Unary::Unpack => return set_pair(regs, c, float::unpack(a)),
    };
    set(regs, c, result);
    Ok(())
}

fn evaluate(gate: Gate, x: bool, y: bool) -> bool {
    match gate {
        Gate::And => x & y,
        Gate::Or => x | y,
        Gate::Nor => !(x | y),
        Gate::AndNot => x & !y,
        Gate::Nand => !(x & y),
        Gate::OrNot => x | !y,
        Gate::Xnor => x == y,
        Gate::Xor => x != y,
    }
}

fn data(regs: &Regs, n: u8) -> u32 {
    regs.d[usize::from(n & 15)]
}

fn set(regs: &mut Regs, n: u8, value: u32) {
    regs.d[usize::from(n & 15)] = value;
}

fn bit(value: u32, n: u8) -> bool {
    value >> (n & 31) & 1 != 0
}

fn even(n: u8) -> Result<u8, Trap> {
    if n & 1 == 0 { Ok(n) } else { Err(Trap::OPD) }
}

fn pair(regs: &Regs, n: u8) -> Result<u64, Trap> {
    Ok(regs.e(even(n)?))
}

fn set_pair(regs: &mut Regs, n: u8, value: u64) -> Result<(), Trap> {
    regs.set_e(even(n)?, value);
    Ok(())
}

/// Result and overflow of a division. The divisions always clear AV.
fn set_quotient(regs: &mut Regs, c: u8, (value, overflow): (u64, bool)) -> Result<(), Trap> {
    set_pair(regs, c, value)?;
    regs.psw.set_overflow(overflow, false);
    Ok(())
}

fn source(value: Value, o: &Operands, regs: &Regs) -> u32 {
    match value {
        Value::Reg => data(regs, o.b),
        Value::Const => o.imm as u32,
    }
}

/// Position and width of a field, 0 to 31 each.
fn bounds(field: Field, o: &Operands, regs: &Regs) -> Result<(u32, u32), Trap> {
    let (pos, width) = match field {
        Field::Const => (o.pos.into(), o.width.into()),
        Field::RegPos => (data(regs, o.d), o.width.into()),
        Field::Pair => {
            let value = pair(regs, o.d)?;
            (value as u32, (value >> 32) as u32)
        }
    };
    Ok((pos & 31, width & 31))
}

fn defined<T>(result: Option<T>, pos: u32, width: u32) -> Result<T, Trap> {
    result.ok_or_else(|| {
        Trap::Unsupported(format!(
            "undefined result for a bit field at {pos} with width {width}"
        ))
    })
}
