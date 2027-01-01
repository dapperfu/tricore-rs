//! Single precision operands, arithmetic, comparison and the reciprocal square root seed.
//!
//! The NaN values, the denormal rule, the compare result bits and the conditions of the flags
//! follow the FPU chapter and the instruction pages of the TC1.6.2 architecture manual from
//! memory (architecture manual not available locally).

use crate::exact::{Exact, Outcome, SINGLE};
use crate::status::{FI, FZ, Rounding};

/// Result for a NaN operand. Its payload is not passed on.
const QUIET_NAN: u32 = 0x7FC0_0000;
/// Infinities of opposite sign were added.
const ADD_NAN: u32 = 0x7FC0_0001;
/// Infinity times zero.
const MUL_NAN: u32 = 0x7FC0_0002;
/// Root of a negative number.
const SQRT_NAN: u32 = 0x7FC0_0004;
/// Zero by zero, or infinity by infinity.
const DIV_NAN: u32 = 0x7FC0_0008;

const SIGN: u32 = 1 << 31;
const INFINITY: u32 = 0x7F80_0000;
const QUIET: u32 = 1 << 22;
const FRACTION: u32 = 0x007F_FFFF;

/// A single precision operand as its register value.
#[derive(Clone, Copy)]
pub(crate) struct Single(pub u32);

impl Single {
    pub const fn neg(self) -> bool {
        self.0 & SIGN != 0
    }
    const fn magnitude(self) -> u32 {
        self.0 & !SIGN
    }
    pub const fn is_nan(self) -> bool {
        self.magnitude() > INFINITY
    }
    pub const fn is_signaling(self) -> bool {
        self.is_nan() && self.0 & QUIET == 0
    }
    pub const fn is_infinite(self) -> bool {
        self.magnitude() == INFINITY
    }
    const fn is_denormal(self) -> bool {
        self.magnitude() != 0 && self.magnitude() <= FRACTION
    }
    /// Zero, or a denormal, which counts as zero.
    const fn is_zero(self) -> bool {
        self.magnitude() <= FRACTION
    }
    /// Value of a finite operand, with a denormal as zero of the same sign.
    pub fn exact(self) -> Exact {
        let mant = if self.is_zero() {
            0
        } else {
            self.0 & FRACTION | (FRACTION + 1)
        };
        Exact {
            neg: self.neg(),
            mant: u128::from(mant),
            exp: (self.magnitude() >> 23) as i32 - 150,
        }
    }
    /// Order of numbers as integers. Both zeros are equal and denormals keep their value.
    fn order(self) -> i64 {
        let magnitude = i64::from(self.magnitude());
        if self.neg() { -magnitude } else { magnitude }
    }
}

/// Outcome of an operation with a NaN operand. Only a signaling one is an invalid operation.
fn nan_operand(operands: &[Single]) -> Option<Outcome> {
    let signaling = operands.iter().any(|x| x.is_signaling());
    operands
        .iter()
        .any(|x| x.is_nan())
        .then(|| Outcome::new(QUIET_NAN, if signaling { FI } else { 0 }))
}

const fn infinity(neg: bool) -> Outcome {
    Outcome::new(if neg { SIGN | INFINITY } else { INFINITY }, 0)
}

/// `x + y`, or `x - y` if `subtract`.
pub(crate) fn add(x: Single, y: Single, subtract: bool, rm: Rounding) -> Outcome {
    if let Some(nan) = nan_operand(&[x, y]) {
        return nan;
    }
    let y_neg = y.neg() ^ subtract;
    match (x.is_infinite(), y.is_infinite()) {
        (true, true) if x.neg() != y_neg => Outcome::new(ADD_NAN, FI),
        (true, _) => infinity(x.neg()),
        (_, true) => infinity(y_neg),
        _ => x
            .exact()
            .plus(y.exact().negated(subtract), rm)
            .pack(&SINGLE, rm),
    }
}

pub(crate) fn mul(x: Single, y: Single, rm: Rounding) -> Outcome {
    if let Some(nan) = nan_operand(&[x, y]) {
        return nan;
    }
    if x.is_infinite() || y.is_infinite() {
        if x.is_zero() || y.is_zero() {
            return Outcome::new(MUL_NAN, FI);
        }
        return infinity(x.neg() ^ y.neg());
    }
    x.exact().times(y.exact()).pack(&SINGLE, rm)
}

/// `acc + x * y`, or `acc - x * y` if `subtract`, rounded once.
pub(crate) fn fused(acc: Single, x: Single, y: Single, subtract: bool, rm: Rounding) -> Outcome {
    if let Some(nan) = nan_operand(&[acc, x, y]) {
        return nan;
    }
    let product_neg = x.neg() ^ y.neg() ^ subtract;
    if x.is_infinite() || y.is_infinite() {
        if x.is_zero() || y.is_zero() {
            return Outcome::new(MUL_NAN, FI);
        }
        if acc.is_infinite() && acc.neg() != product_neg {
            return Outcome::new(ADD_NAN, FI);
        }
        return infinity(product_neg);
    }
    if acc.is_infinite() {
        return infinity(acc.neg());
    }
    let product = x.exact().times(y.exact()).negated(subtract);
    acc.exact().plus(product, rm).pack(&SINGLE, rm)
}

pub(crate) fn div(x: Single, y: Single, rm: Rounding) -> Outcome {
    if let Some(nan) = nan_operand(&[x, y]) {
        return nan;
    }
    let neg = x.neg() ^ y.neg();
    if x.is_infinite() && y.is_infinite() || x.is_zero() && y.is_zero() {
        return Outcome::new(DIV_NAN, FI);
    }
    if x.is_infinite() {
        return infinity(neg);
    }
    if y.is_zero() {
        return Outcome::new(infinity(neg).value, FZ);
    }
    if y.is_infinite() || x.is_zero() {
        return Outcome::new(if neg { SIGN } else { 0 }, 0);
    }
    x.exact().over(y.exact()).pack(&SINGLE, rm)
}

/// CMP.F. Bits 0 to 3: less, equal, greater, unordered. Bits 4 and 5: `x` or `y` is denormal.
/// It is the one operation that sees the value of a denormal operand.
pub(crate) fn compare(x: Single, y: Single) -> Outcome {
    let relation = if x.is_nan() || y.is_nan() {
        1 << 3
    } else {
        match x.order().cmp(&y.order()) {
            std::cmp::Ordering::Less => 1,
            std::cmp::Ordering::Equal => 1 << 1,
            std::cmp::Ordering::Greater => 1 << 2,
        }
    };
    let denormal = u32::from(x.is_denormal()) << 4 | u32::from(y.is_denormal()) << 5;
    let signaling = x.is_signaling() || y.is_signaling();
    Outcome::new(relation | denormal, if signaling { FI } else { 0 })
}

/// QSEED.F, approximately `1 / sqrt(x)`.
///
/// Not bit exact: the seed table of the hardware is not published. The architecture promises an
/// accuracy of 6.75 bits, which is a relative error below 1 %. This is the root rounded to nine
/// significant bits, an error of at most 2^-9. It stays coarse on purpose, so firmware that
/// forgets its refinement steps does not look correct here.
pub(crate) fn reciprocal_root_seed(x: Single) -> Outcome {
    const SEED_BITS: u32 = 9;
    if let Some(nan) = nan_operand(&[x]) {
        return nan;
    }
    if x.is_zero() {
        return infinity(x.neg());
    }
    if x.neg() {
        return Outcome::new(SQRT_NAN, FI);
    }
    if x.is_infinite() {
        return Outcome::new(0, 0);
    }
    let Exact { mant, exp, .. } = x.exact();
    // An even exponent halves exactly.
    let odd = exp & 1;
    let root = ((1u128 << 80) / (mant << odd)).isqrt();
    let drop = root.ilog2() + 1 - SEED_BITS;
    let seed = Exact {
        neg: false,
        mant: (root >> (drop - 1)).div_ceil(2),
        exp: drop as i32 - 40 - (exp - odd) / 2,
    };
    seed.pack(&SINGLE, Rounding::Nearest)
}
