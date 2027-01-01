//! Division. All 64-bit values are the remainder in the high word and the quotient in the low
//! word, as the instructions keep them in an extended register.
use crate::op::DivInit;

fn pair(remainder: u32, quotient: u32) -> u64 {
    u64::from(remainder) << 32 | u64::from(quotient)
}

/// Start value and overflow of DVINIT. The byte and halfword forms place the dividend so that
/// one or two steps are enough; the free low bits get the sign of the quotient.
pub fn init(kind: DivInit, dividend: u32, divisor: u32) -> (u64, bool) {
    let signed = i64::from(dividend as i32) as u64;
    let unsigned = u64::from(dividend);
    let negative = (dividend ^ divisor) >> 31 != 0;
    let fill = |bits: u32| if negative { (1u64 << bits) - 1 } else { 0 };
    let (value, most_negative) = match kind {
        DivInit::Word => (signed, Some(i32::MIN)),
        DivInit::Half => (signed << 16 | fill(16), Some(i16::MIN.into())),
        DivInit::Byte => (signed << 24 | fill(24), Some(i8::MIN.into())),
        DivInit::WordUnsigned => (unsigned, None),
        DivInit::HalfUnsigned => (unsigned << 16, None),
        DivInit::ByteUnsigned => (unsigned << 24, None),
    };
    let overflow =
        divisor == 0 || divisor == u32::MAX && most_negative.is_some_and(|m| dividend == m as u32);
    (value, overflow)
}

/// Eight quotient bits of a signed division. A negative quotient is built in one's complement,
/// and the remainder keeps the sign of the dividend; `adjust` corrects both.
pub fn step_signed(value: u64, divisor: u32) -> u64 {
    let divisor = i64::from(divisor as i32);
    let mut remainder = i64::from((value >> 32) as i32);
    let mut quotient = value as u32;
    let dividend_negative = remainder < 0;
    let quotient_negative = dividend_negative != (divisor < 0);
    let addend = if quotient_negative { divisor } else { -divisor };
    for _ in 0..8 {
        remainder = remainder << 1 | i64::from(quotient >> 31);
        let reduced = remainder + addend;
        let taken = (reduced < 0) == dividend_negative;
        if taken {
            remainder = reduced;
        }
        quotient = quotient << 1 | u32::from(taken != quotient_negative);
    }
    pair(remainder as u32, quotient)
}

/// Eight quotient bits of an unsigned division.
pub fn step_unsigned(value: u64, divisor: u32) -> u64 {
    let divisor = u64::from(divisor);
    let mut remainder = value >> 32;
    let mut quotient = value as u32;
    for _ in 0..8 {
        remainder = remainder << 1 | u64::from(quotient >> 31);
        let taken = remainder >= divisor;
        if taken {
            remainder -= divisor;
        }
        quotient = quotient << 1 | u32::from(taken);
    }
    pair(remainder as u32, quotient)
}

/// Final correction of a signed division, see `step_signed`. The manual (page 3-88) leaves the
/// result undefined when the remainder does not fit the divisor. This continues the calculation.
pub fn adjust(value: u64, divisor: u32) -> u64 {
    let (remainder, quotient) = ((value >> 32) as u32, value as u32);
    let negative = (remainder as i32) < 0;
    let quotient_negative = negative != ((divisor as i32) < 0);
    let equal = negative && remainder == divisor;
    let opposite = negative && remainder == divisor.wrapping_neg();
    let increment = quotient_negative && !opposite || equal;
    pair(
        if equal || opposite { 0 } else { remainder },
        quotient.wrapping_add(increment.into()),
    )
}

/// DIV: result and overflow. An overflow saturates the quotient and clears the remainder.
pub fn signed(dividend: u32, divisor: u32) -> (u64, bool) {
    let (n, d) = (dividend as i32, divisor as i32);
    match (n.checked_div(d), n.checked_rem(d)) {
        (Some(quotient), Some(remainder)) => (pair(remainder as u32, quotient as u32), false),
        _ if d == 0 && n < 0 => (pair(0, i32::MIN as u32), true),
        _ => (pair(0, i32::MAX as u32), true),
    }
}

/// DIV.U: result and overflow.
pub fn unsigned(dividend: u32, divisor: u32) -> (u64, bool) {
    if divisor == 0 {
        (pair(0, u32::MAX), true)
    } else {
        (pair(dividend % divisor, dividend / divisor), false)
    }
}
