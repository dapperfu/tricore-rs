//! Conversions between single precision and integers, Q31 fractions and half precision.
//!
//! Saturation values, the zero for a NaN and the flag conditions follow the instruction pages of
//! the TC1.6.2 architecture manual from memory (architecture manual not available locally).

use crate::exact::{Exact, HALF, Outcome, SINGLE};
use crate::single::Single;
use crate::status::{FI, FV, FX, Rounding};
use tricore_base::sext;

/// Converts to an integer in units of `2^unit` that lies in `min..=max`, and saturates.
/// An invalid operation does not report an inexact result as well.
fn to_integer(x: Single, unit: i32, min: i64, max: i64, rm: Rounding) -> Outcome {
    if x.is_nan() {
        return Outcome::new(0, FI);
    }
    let limit = Outcome::new(if x.neg() { min } else { max } as u32, FI);
    let exact = x.exact();
    // Below 2^33 units the rounded magnitude fits, and above it every range ends.
    let huge = !exact.is_zero() && exact.exp + exact.mant.ilog2() as i32 - unit > 32;
    if x.is_infinite() || huge {
        return limit;
    }
    // A negative number is invalid for an unsigned result even if it rounds to zero.
    if min == 0 && exact.neg && !exact.is_zero() {
        return limit;
    }
    let (magnitude, inexact) = exact.rounded(unit, rm);
    let value = if exact.neg {
        -(magnitude as i64)
    } else {
        magnitude as i64
    };
    if value < min || value > max {
        return limit;
    }
    Outcome::new(value as u32, if inexact { FX } else { 0 })
}

pub(crate) fn to_signed(x: Single, rm: Rounding) -> Outcome {
    to_integer(x, 0, i32::MIN.into(), i32::MAX.into(), rm)
}

pub(crate) fn to_unsigned(x: Single, rm: Rounding) -> Outcome {
    to_integer(x, 0, 0, u32::MAX.into(), rm)
}

/// Flags of FTOIZ, FTOUZ and FTOQ31Z. These report an invalid operation as inexact, too, because
/// the saturated result differs from the operand. FTOI, FTOU and FTOQ31 do not.
/// Reference: TC1.6.2 architecture manual volume 2, pages 3-407 to 3-412
pub(crate) fn truncated(outcome: Outcome) -> Outcome {
    let inexact = if outcome.raised & FI != 0 { FX } else { 0 };
    Outcome::new(outcome.value, outcome.raised | inexact)
}

/// The signed exponent adjustment of the Q31 conversions, D[b][8:0].
const fn adjustment(scale: u32) -> i32 {
    sext(scale & 0x1FF, 9)
}

/// `x * 2^-scale` as a Q31 fraction.
pub(crate) fn to_q31(x: Single, scale: u32, rm: Rounding) -> Outcome {
    let unit = adjustment(scale) - 31;
    to_integer(x, unit, i32::MIN.into(), i32::MAX.into(), rm)
}

/// The Q31 fraction `value` times `2^scale`. An overflow reports only an inexact result.
/// Reference: TC1.6.2 architecture manual volume 2, page 3-423
pub(crate) fn from_q31(value: u32, scale: u32, rm: Rounding) -> Outcome {
    let Outcome { value, raised } =
        Exact::from_int(value as i32, adjustment(scale) - 31).pack(&SINGLE, rm);
    Outcome::new(value, raised & !FV)
}

pub(crate) fn from_signed(value: u32, rm: Rounding) -> Outcome {
    Exact::from_int(value as i32, 0).pack(&SINGLE, rm)
}

pub(crate) fn from_unsigned(value: u32, rm: Rounding) -> Outcome {
    let exact = Exact {
        neg: false,
        mant: u128::from(value),
        exp: 0,
    };
    exact.pack(&SINGLE, rm)
}

const HALF_INFINITY: u32 = 0x7C00;

/// FTOHP. A NaN keeps its two highest and eight lowest fraction bits. Bit 8 is set if none of
/// them is, because the result would read as infinity.
pub(crate) fn to_half(x: Single, rm: Rounding) -> Outcome {
    let sign = x.0 >> 16 & 0x8000;
    if x.is_nan() {
        let kept = x.0 >> 13 & 0x300 | x.0 & 0xFF;
        let payload = if kept == 0 { 1 << 8 } else { kept };
        let raised = if x.is_signaling() { FI } else { 0 };
        return Outcome::new(sign | HALF_INFINITY | payload, raised);
    }
    if x.is_infinite() {
        return Outcome::new(sign | HALF_INFINITY, 0);
    }
    x.exact().pack(&HALF, rm)
}

/// HPTOF, from the low half of the register. Every half precision number is exact in single
/// precision, denormal ones included.
pub(crate) fn from_half(register: u32) -> Outcome {
    let sign = (register & 0x8000) << 16;
    let (field, fraction) = (register >> 10 & 0x1F, register & 0x3FF);
    if field == 0x1F {
        let single = sign | 0x7F80_0000 | (fraction & 0x300) << 13 | fraction & 0xFF;
        let raised = if Single(single).is_signaling() { FI } else { 0 };
        return Outcome::new(single, raised);
    }
    let hidden = if field == 0 { 0 } else { 1 << 10 };
    let exact = Exact {
        neg: sign != 0,
        mant: u128::from(fraction | hidden),
        exp: field.max(1) as i32 - 25,
    };
    exact.pack(&SINGLE, Rounding::Nearest)
}
