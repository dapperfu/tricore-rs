use crate::op::{Acc, Form, Halves, Op, Part, Source};
use tricore_base::{Env, Flow, Operands, Regs, Trap};

/// Added to a product before its lower halfword is dropped.
const ROUND: i128 = 0x8000;

/// An accumulator lane after saturation, with its contribution to PSW.
#[derive(Clone, Copy)]
struct Lane {
    value: u64,
    v: bool,
    av: bool,
}

/// Number format of an accumulator lane.
#[derive(Clone, Copy)]
struct Format {
    bits: u32,
    signed: bool,
    saturate: bool,
}

impl Format {
    /// Overflow and advance overflow come from the exact result, before saturation.
    fn finish(self, exact: i128) -> Lane {
        let (min, max) = if self.signed {
            (-(1i128 << (self.bits - 1)), (1i128 << (self.bits - 1)) - 1)
        } else {
            (0, (1i128 << self.bits) - 1)
        };
        let limited = if self.saturate {
            exact.clamp(min, max)
        } else {
            exact
        };
        let mask = u64::MAX >> (64 - self.bits);
        Lane {
            value: limited as u64 & mask,
            v: exact < min || exact > max,
            av: (exact >> (self.bits - 1) ^ exact >> (self.bits - 2)) & 1 != 0,
        }
    }
}

/// Purpose: Runs every multiply operation through the same stages: multiply, shift, accumulate,
/// round, saturate.
/// Rationale: The accumulator works on exact `i128` values, so each overflow rule is one
/// comparison with the limits of the result.
/// Constraints: A shift `n` of 2 or 3 is unsupported, because its result is undefined. MULMS.H is
/// unsupported, because the manual does not have it. Only the assembler knows it.
/// Requirements: None
/// Plans: 68@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Plans: 37@plans/20270101_023010_examples-gcc-socketcan-dbc.md
/// Reference: TC1.6.2 architecture manual, volume 2 (2020-01-15), pages 3-187 to 3-290, MADD to
/// MULR.Q. Section 1.5: V and AV come from the result before saturation.
#[inline(always)]
pub fn execute<E: Env + ?Sized>(
    op: Op,
    o: &Operands,
    _len: u32,
    regs: &mut Regs,
    _env: &mut E,
) -> Result<Flow, Trap> {
    if op.wide_result() && o.c & 1 != 0 || op.wide_accumulator() && o.d & 1 != 0 {
        return Err(Trap::OPD);
    }
    if o.n > 1 {
        return Err(Trap::Unsupported(format!(
            "multiply with the reserved shift n={}",
            o.n
        )));
    }
    match op {
        Op::Integer {
            acc,
            source,
            signed,
            wide,
            saturate,
        } => {
            let a = data(regs, o.a);
            let b = match source {
                Source::Immediate => o.imm as u32,
                Source::Register | Source::Short => data(regs, o.b),
            };
            if !wide && signed && !saturate {
                /*
                 * Purpose: Avoid `i128` for most of what compilers produce.
                 * Assumptions: 32 x 32 + 32 bits fit in 64.
                 * Requirements: None
                 * Plans: 37@plans/20270101_152202_faster-cpu-execution.md
                 */
                let product = i64::from(a as i32) * i64::from(b as i32);
                let base = i64::from(data(regs, o.d) as i32);
                let exact = match acc {
                    Acc::Load => product,
                    Acc::Add | Acc::AddSub => base + product,
                    Acc::Sub | Acc::SubAdd => base - product,
                };
                let lane = Lane {
                    value: u64::from(exact as u32),
                    v: exact != i64::from(exact as i32),
                    av: (exact >> 31 ^ exact >> 30) & 1 != 0,
                };
                store(regs, o.c, false, lane);
                return Ok(Flow::Next);
            }
            let product = if signed {
                i128::from(i64::from(a as i32) * i64::from(b as i32))
            } else {
                i128::from(u64::from(a) * u64::from(b))
            };
            let format = Format {
                bits: if wide { 64 } else { 32 },
                signed,
                saturate,
            };
            let base = accumulator(acc, regs, o.d, format);
            store(
                regs,
                o.c,
                wide,
                format.finish(accumulate(acc, base, product)),
            );
        }
        Op::Fraction {
            acc,
            parts,
            wide,
            round,
            saturate,
        } => {
            let (product, dropped) =
                fraction_product(data(regs, o.a), data(regs, o.b), parts, wide, o.n);
            let format = Format {
                bits: if wide { 64 } else { 32 },
                signed: true,
                saturate,
            };
            let base = accumulator(acc, regs, o.d, format);
            let lane = if round {
                let mut lane = round_lane(acc, base, product, format);
                lane.value &= 0xFFFF_0000;
                lane
            } else {
                format.finish(accumulate(acc, base << dropped, product) >> dropped)
            };
            store(regs, o.c, wide, lane);
        }
        Op::Packed {
            acc: Acc::Load,
            form: Form::Merged,
            saturate: true,
            ..
        } => return Err(Trap::Unsupported("MULMS.H".into())),
        Op::Packed {
            acc,
            halves,
            form,
            saturate,
        } => packed(regs, o, acc, halves, form, saturate),
    }
    Ok(Flow::Next)
}

fn data(regs: &Regs, n: u8) -> u32 {
    regs.d[usize::from(n & 15)]
}

fn store(regs: &mut Regs, c: u8, wide: bool, lane: Lane) {
    if wide {
        regs.set_e(c, lane.value);
    } else {
        regs.d[usize::from(c & 15)] = lane.value as u32;
    }
    regs.psw.set_overflow(lane.v, lane.av);
}

/// The single accumulator of an operation that has one.
fn accumulator(acc: Acc, regs: &Regs, d: u8, format: Format) -> i128 {
    match (acc, format.bits, format.signed) {
        (Acc::Load, ..) => 0,
        (_, 64, true) => i128::from(regs.e(d) as i64),
        (_, 64, false) => i128::from(regs.e(d)),
        (_, _, true) => i128::from(data(regs, d) as i32),
        (_, _, false) => i128::from(data(regs, d)),
    }
}

/// Accumulates a single product, or the upper one of a packed operation.
fn accumulate(acc: Acc, base: i128, product: i128) -> i128 {
    match acc {
        Acc::Load | Acc::Add | Acc::AddSub => base + product,
        Acc::Sub | Acc::SubAdd => base - product,
    }
}

/// The accumulator stage that applies to the lower product.
const fn lower(acc: Acc) -> Acc {
    match acc {
        Acc::AddSub => Acc::Sub,
        Acc::SubAdd => Acc::Add,
        other => other,
    }
}

/// MULR does not round the product that the multiplier limited to 0x7FFFFFFF. Rounding moves
/// no other product past that value, so a limit has the same effect.
fn round_lane(acc: Acc, base: i128, product: i128, format: Format) -> Lane {
    let sum = accumulate(acc, base, product) + ROUND;
    format.finish(if acc == Acc::Load {
        sum.min(i128::from(i32::MAX))
    } else {
        sum
    })
}

/// Halfword product in Q31. -1 times -1 has no Q31 value and gives the largest one.
fn half_product(a: i16, b: i16, n: u8) -> i64 {
    if n == 1 && a == i16::MIN && b == i16::MIN {
        i64::from(i32::MAX)
    } else {
        i64::from(i32::from(a) * i32::from(b)) << n
    }
}

/// A product and the number of its low bits that lie below the accumulator. They drop out only
/// after the accumulation, so a subtraction borrows from them (MSUB.Q, volume 2, page 3-246).
/// A product of two halfwords starts at bit 16 of a wide result.
fn fraction_product(a: u32, b: u32, parts: (Part, Part), wide: bool, n: u8) -> (i128, u32) {
    let (value, scale) = match parts {
        (Part::Word, Part::Word) => (
            i128::from(i64::from(a as i32) * i64::from(b as i32)) << n,
            32,
        ),
        (Part::Word, part) => {
            let product = i64::from(a as i32) * i64::from(half(b, part == Part::Upper));
            (i128::from(product << n), 16)
        }
        (first, second) => {
            let product = half_product(
                half(a, first == Part::Upper),
                half(b, second == Part::Upper),
                n,
            );
            return (i128::from(product) << if wide { 16 } else { 0 }, 0);
        }
    };
    (value, if wide { 0 } else { scale })
}

const fn half(value: u32, upper: bool) -> i16 {
    if upper {
        (value >> 16) as i16
    } else {
        value as i16
    }
}

/// Upper and lower product. UU also exchanges the halves of the first factor.
fn half_products(a: u32, b: u32, halves: Halves, n: u8) -> (i128, i128) {
    let (a1, b1, b0) = match halves {
        Halves::Ul => (true, true, false),
        Halves::Lu => (true, false, true),
        Halves::Ll => (true, false, false),
        Halves::Uu => (false, true, true),
    };
    (
        i128::from(half_product(half(a, a1), half(b, b1), n)),
        i128::from(half_product(half(a, !a1), half(b, b0), n)),
    )
}

fn packed(regs: &mut Regs, o: &Operands, acc: Acc, halves: Halves, form: Form, saturate: bool) {
    let (upper, lower_product) = half_products(data(regs, o.a), data(regs, o.b), halves, o.n);
    if form == Form::Merged {
        let format = Format {
            bits: 64,
            signed: true,
            saturate,
        };
        let sum = match acc {
            Acc::AddSub | Acc::SubAdd => upper - lower_product,
            Acc::Load | Acc::Add | Acc::Sub => upper + lower_product,
        };
        let base = accumulator(acc, regs, o.d, format);
        let lane = format.finish(accumulate(acc, base, sum << 16));
        store(regs, o.c, true, lane);
        return;
    }

    let format = Format {
        bits: 32,
        signed: true,
        saturate,
    };
    let word = |value: u32| i128::from(value as i32);
    let (base1, base0) = match (acc, form) {
        (Acc::Load, _) => (0, 0),
        (_, Form::Rounded) => {
            let value = data(regs, o.d);
            (word(value & 0xFFFF_0000), word(value << 16))
        }
        _ => {
            let value = regs.e(o.d);
            (word((value >> 32) as u32), word(value as u32))
        }
    };
    let (lane1, lane0) = if form == Form::Words {
        (
            format.finish(accumulate(acc, base1, upper)),
            format.finish(accumulate(lower(acc), base0, lower_product)),
        )
    } else {
        (
            round_lane(acc, base1, upper, format),
            round_lane(lower(acc), base0, lower_product, format),
        )
    };
    let (wide, value) = if form == Form::Words {
        (true, lane1.value << 32 | lane0.value)
    } else {
        (false, lane1.value & 0xFFFF_0000 | lane0.value >> 16)
    };
    let result = Lane {
        value,
        v: lane1.v || lane0.v,
        av: lane1.av || lane0.av,
    };
    store(regs, o.c, wide, result);
}
