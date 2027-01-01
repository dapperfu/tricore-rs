//! Lane arithmetic without register state.

use crate::op::{Arith, Cond, Extreme, Lane, Logic, Range};

/// Result of an operation that sets the overflow flags.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub value: u32,
    /// V: a lane left its range.
    pub overflow: bool,
    /// AV: the top two bits of a lane differ.
    pub advance: bool,
}

const fn mask(bits: u32) -> u32 {
    u32::MAX >> (32 - bits)
}

/// The lane at bit `low`, extended to 64 bits.
const fn lane_value(word: u32, low: u32, bits: u32, signed: bool) -> i64 {
    let top = word << (32 - bits - low);
    if signed {
        (top as i32 >> (32 - bits)) as i64
    } else {
        (top >> (32 - bits)) as i64
    }
}

const fn limits(bits: u32, signed: bool) -> (i64, i64) {
    if signed {
        (-(1 << (bits - 1)), (1 << (bits - 1)) - 1)
    } else {
        (0, (1 << bits) - 1)
    }
}

fn lanes(lane: Lane) -> impl Iterator<Item = u32> {
    (0..32).step_by(lane as usize)
}

/// Applies `f` to each pair of lanes and joins the results.
fn map_lanes(lane: Lane, signed: bool, a: u32, b: u32, mut f: impl FnMut(i64, i64) -> u32) -> u32 {
    let bits = lane as u32;
    lanes(lane).fold(0, |word, low| {
        let (x, y) = (
            lane_value(a, low, bits, signed),
            lane_value(b, low, bits, signed),
        );
        word | (f(x, y) & mask(bits)) << low
    })
}

/// Arithmetic per lane. The flags are the OR over the lanes of the exact results.
#[inline]
pub fn arith(op: Arith, lane: Lane, range: Range, a: u32, b: u32) -> Outcome {
    if let (Arith::Add | Arith::Sub | Arith::Rsub, Lane::W, Range::Wrap) = (op, lane, range) {
        /*
         * Purpose: Shorten most of what compilers produce.
         * Requirements: None
         * Plans: 37@plans/20270101_152202_faster-cpu-execution.md
         */
        let (x, y) = (a as i32, b as i32);
        let (value, overflow) = match op {
            Arith::Sub => x.overflowing_sub(y),
            Arith::Rsub => y.overflowing_sub(x),
            _ => x.overflowing_add(y),
        };
        return Outcome {
            value: value as u32,
            overflow,
            advance: (value ^ value << 1) < 0,
        };
    }
    lanes_arith(op, lane, range, a, b)
}

fn lanes_arith(op: Arith, lane: Lane, range: Range, a: u32, b: u32) -> Outcome {
    let bits = lane as u32;
    let signed = range != Range::Unsigned;
    let (min, max) = limits(bits, signed);
    let mut out = Outcome::default();
    out.value = map_lanes(lane, signed, a, b, |x, y| {
        let exact = match op {
            Arith::Add => x + y,
            Arith::Sub => x - y,
            Arith::Rsub => y - x,
            Arith::AbsDif => (x - y).abs(),
            Arith::Abs => y.abs(),
        };
        out.overflow |= exact < min || exact > max;
        out.advance |= top_bits_differ(exact, bits);
        match range {
            Range::Wrap => exact as u32,
            Range::Signed | Range::Unsigned => exact.clamp(min, max) as u32,
        }
    });
    out
}

const fn top_bits_differ(value: i64, bits: u32) -> bool {
    (value ^ value << 1) >> (bits - 1) & 1 != 0
}

/// Word addition, or subtraction as the addition of the complement, and its carry out.
pub fn add_with_carry(a: u32, b: u32, subtract: bool, carry: bool) -> (Outcome, bool) {
    let b = if subtract { !b } else { b };
    let wide = u64::from(a) + u64::from(b) + u64::from(carry);
    let exact = i64::from(a as i32) + i64::from(b as i32) + i64::from(carry);
    let value = wide as u32;
    let out = Outcome {
        value,
        overflow: exact != i64::from(value as i32),
        advance: top_bits_differ(exact, 32),
    };
    (out, wide >> 32 != 0)
}

pub const fn logic(op: Logic, a: u32, b: u32) -> u32 {
    match op {
        Logic::And => a & b,
        Logic::Nand => !(a & b),
        Logic::Or => a | b,
        Logic::Nor => !(a | b),
        Logic::Xor => a ^ b,
        Logic::Xnor => !(a ^ b),
        Logic::Andn => a & !b,
        Logic::Orn => a | !b,
    }
}

const fn holds(cond: Cond, x: i64, y: i64) -> bool {
    match cond {
        Cond::Eq => x == y,
        Cond::Ne => x != y,
        Cond::Lt | Cond::LtU => x < y,
        Cond::Ge | Cond::GeU => x >= y,
    }
}

const fn is_signed(cond: Cond) -> bool {
    !matches!(cond, Cond::LtU | Cond::GeU)
}

/// Compares the lowest lane.
pub const fn compare(cond: Cond, lane: Lane, a: u32, b: u32) -> bool {
    let (bits, signed) = (lane as u32, is_signed(cond));
    holds(
        cond,
        lane_value(a, 0, bits, signed),
        lane_value(b, 0, bits, signed),
    )
}

pub fn compare_lanes(cond: Cond, lane: Lane, a: u32, b: u32) -> u32 {
    map_lanes(lane, is_signed(cond), a, b, |x, y| {
        if holds(cond, x, y) { u32::MAX } else { 0 }
    })
}

pub fn any_equal(lane: Lane, a: u32, b: u32) -> bool {
    compare_lanes(Cond::Eq, lane, a, b) != 0
}

const fn extreme_order(op: Extreme) -> (Cond, bool) {
    match op {
        Extreme::Min => (Cond::Lt, true),
        Extreme::MinU => (Cond::LtU, true),
        Extreme::Max => (Cond::Lt, false),
        Extreme::MaxU => (Cond::LtU, false),
    }
}

pub fn extreme(op: Extreme, lane: Lane, a: u32, b: u32) -> u32 {
    let (less, minimum) = extreme_order(op);
    map_lanes(lane, is_signed(less), a, b, |x, y| {
        (if minimum { x.min(y) } else { x.max(y) }) as u32
    })
}

pub fn saturate(lane: Lane, range: Range, value: u32) -> u32 {
    let signed = range != Range::Unsigned;
    let (min, max) = limits(lane as u32, signed);
    lane_value(value, 0, 32, signed).clamp(min, max) as u32
}

/// One step of IXMAX or IXMIN. `state` holds, from the low halfword up, the index of the next
/// pair, the index of the best value, and the best value. Of two equal values the first wins,
/// and the best value of the state wins over an equal new one.
pub fn indexed(op: Extreme, state: u64, pair: u32) -> u64 {
    let (less, minimum) = extreme_order(op);
    let better = |x: u32, y: u32| {
        let (x, y) = if minimum { (x, y) } else { (y, x) };
        compare(less, Lane::H, x, y)
    };
    let index = state as u32 & 0xFFFF;
    let (mut best_index, mut best) = (state as u32 >> 16, (state >> 32) as u32 & 0xFFFF);
    let (low, high) = (pair & 0xFFFF, pair >> 16);
    let (candidate, offset) = if better(high, low) {
        (high, 1)
    } else {
        (low, 0)
    };
    if better(candidate, best) {
        (best, best_index) = (candidate, (index + offset) & 0xFFFF);
    }
    let next = (index + 2) & 0xFFFF;
    u64::from(best) << 32 | u64::from(best_index << 16 | next)
}
