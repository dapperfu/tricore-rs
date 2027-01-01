//! Exact binary numbers and the one place that rounds them.
//!
//! An operation builds its mathematically exact result first and rounds once, so the fused
//! operations and all rounding modes share this code. No host floating point is involved.

use crate::status::{FU, FV, FX, Rounding};

/// A result register value with the exceptions that it raised.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub value: u32,
    pub raised: u32,
}

impl Outcome {
    pub const fn new(value: u32, raised: u32) -> Self {
        Outcome { value, raised }
    }
}

/// The number `mant * 2^exp`, negated if `neg`. Zero keeps its sign.
///
/// Where a result is too long, the lowest bit of `mant` stands for all bits below it. Such a
/// mantissa has far more bits than any format, so rounding cannot see the difference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exact {
    pub neg: bool,
    pub mant: u128,
    pub exp: i32,
}

/// A binary interchange format.
pub(crate) struct Format {
    /// Significant bits, with the hidden one.
    precision: i32,
    /// Largest exponent, which is also the bias.
    max_exp: i32,
    sign: u32,
    /// Whether a tiny result stays denormal instead of becoming zero.
    denormal: bool,
}

pub(crate) const SINGLE: Format = Format {
    precision: 24,
    max_exp: 127,
    sign: 1 << 31,
    denormal: false,
};

/// Reference: TC1.6.2 architecture manual volume 2, pages 1-13 and 3-413, for denormal results
pub(crate) const HALF: Format = Format {
    precision: 11,
    max_exp: 15,
    sign: 1 << 15,
    denormal: true,
};

impl Format {
    const fn infinity(&self) -> u32 {
        (2 * self.max_exp as u32 + 1) << (self.precision - 1)
    }
}

impl Exact {
    pub fn from_int(value: i32, exp: i32) -> Self {
        Exact {
            neg: value < 0,
            mant: u128::from(value.unsigned_abs()),
            exp,
        }
    }

    pub const fn is_zero(self) -> bool {
        self.mant == 0
    }

    pub const fn negated(self, neg: bool) -> Self {
        Exact {
            neg: self.neg ^ neg,
            ..self
        }
    }

    /// Product. The mantissas are those of single precision numbers.
    pub fn times(self, other: Self) -> Self {
        Exact {
            neg: self.neg ^ other.neg,
            mant: self.mant * other.mant,
            exp: self.exp + other.exp,
        }
    }

    /// Quotient of two nonzero single precision numbers.
    pub fn over(self, other: Self) -> Self {
        const SCALE: i32 = 40;
        let dividend = self.mant << SCALE;
        let rest = !dividend.is_multiple_of(other.mant);
        Exact {
            neg: self.neg ^ other.neg,
            mant: (dividend / other.mant) | u128::from(rest),
            exp: self.exp - other.exp - SCALE,
        }
    }

    /// Sum of a single precision number and a number of at most 48 bits.
    pub fn plus(self, other: Self, rm: Rounding) -> Self {
        // Beyond this distance the smaller number is below every bit that rounding looks at.
        const REACH: i32 = 64;
        match (self.is_zero(), other.is_zero()) {
            (true, true) if self.neg == other.neg => return self,
            (true, true) => return Self::cancelled(rm),
            (true, false) => return other,
            (false, true) => return self,
            (false, false) => {}
        }
        let (high, low) = if self.exp >= other.exp {
            (self, other)
        } else {
            (other, self)
        };
        let distance = high.exp - low.exp;
        let (wide, small, exp) = if distance <= REACH {
            (high.mant << distance, low.mant, low.exp)
        } else {
            (high.mant << REACH, 1, high.exp - REACH)
        };
        if high.neg == low.neg {
            return Exact {
                neg: high.neg,
                mant: wide + small,
                exp,
            };
        }
        if wide == small {
            return Self::cancelled(rm);
        }
        Exact {
            neg: if wide > small { high.neg } else { low.neg },
            mant: wide.abs_diff(small),
            exp,
        }
    }

    /// Zero as the difference of equal numbers.
    fn cancelled(rm: Rounding) -> Self {
        Exact {
            neg: rm == Rounding::Down,
            mant: 0,
            exp: 0,
        }
    }

    /// Magnitude in units of `2^unit`, and whether rounding changed it. The caller ensures that
    /// the result fits.
    pub fn rounded(self, unit: i32, rm: Rounding) -> (u128, bool) {
        let drop = unit - self.exp;
        if drop <= 0 {
            return (self.mant << -drop, false);
        }
        // All mantissas are shorter than 127 bits, so a longer shift gives the same answer.
        let drop = drop.min(127);
        let kept = self.mant >> drop;
        let lost = self.mant & ((1 << drop) - 1);
        let half = 1 << (drop - 1);
        let up = match rm {
            Rounding::Nearest => lost > half || lost == half && kept & 1 != 0,
            Rounding::Up => lost != 0 && !self.neg,
            Rounding::Down => lost != 0 && self.neg,
            Rounding::Zero => false,
        };
        (kept + u128::from(up), lost != 0)
    }

    /// Converts to a format. A result is tiny when it is so before rounding.
    pub fn pack(self, format: &Format, rm: Rounding) -> Outcome {
        let sign = if self.neg { format.sign } else { 0 };
        if self.is_zero() {
            return Outcome::new(sign, 0);
        }
        let fraction = format.precision - 1;
        let top = self.exp + self.mant.ilog2() as i32;
        let min_exp = 1 - format.max_exp;
        let tiny = top < min_exp;
        if tiny && !format.denormal {
            return Outcome::new(sign, FU | FX);
        }
        let exp = top.max(min_exp);
        let (mant, inexact) = self.rounded(exp - fraction, rm);
        // The hidden bit adds one to the exponent field, and so does a carry out of rounding.
        let field = (exp + format.max_exp - 1) as u32;
        let magnitude = (field << fraction) + mant as u32;
        let infinity = format.infinity();
        if magnitude >= infinity {
            let away = match rm {
                Rounding::Nearest => true,
                Rounding::Up => !self.neg,
                Rounding::Down => self.neg,
                Rounding::Zero => false,
            };
            return Outcome::new(sign | (infinity - u32::from(!away)), FV | FX);
        }
        // An exact denormal is no underflow.
        let raised = match (inexact, tiny) {
            (false, _) => 0,
            (true, false) => FX,
            (true, true) => FU | FX,
        };
        Outcome::new(sign | magnitude, raised)
    }
}
