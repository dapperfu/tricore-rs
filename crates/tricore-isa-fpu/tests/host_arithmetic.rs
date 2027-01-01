//! Properties against the floating point of the host, where IEEE 754 and TriCore agree.

mod common;

use common::{DOWN, NEAREST, UP, ZERO, run};
use proptest::prelude::*;
use tricore_isa_fpu::{FU, FX, Op};

/// Normal numbers of both signs over the whole range.
fn normal() -> impl Strategy<Value = f32> {
    (any::<u32>(), 1u32..255)
        .prop_map(|(bits, exponent)| f32::from_bits(bits & 0x807F_FFFF | exponent << 23))
}

/// Normal numbers whose products are too small for a normal number.
fn small() -> impl Strategy<Value = f32> {
    (any::<u32>(), 1u32..63)
        .prop_map(|(bits, exponent)| f32::from_bits(bits & 0x807F_FFFF | exponent << 23))
}

/// Normal numbers of similar size, so that sums cancel and quotients stay in range.
fn near_one() -> impl Strategy<Value = f32> {
    (any::<u32>(), 100u32..155)
        .prop_map(|(bits, exponent)| f32::from_bits(bits & 0x807F_FFFF | exponent << 23))
}

fn either() -> impl Strategy<Value = f32> {
    prop_oneof![normal(), near_one()]
}

fn value(op: Op, rm: u32, operands: [f32; 3]) -> f32 {
    f32::from_bits(run(op, rm, operands.map(f32::to_bits)).0)
}

/// The smallest normal number may be a tiny result that the host rounded up.
fn comparable(x: f32) -> bool {
    x == 0.0 || x.abs() > f32::MIN_POSITIVE
}

/// The single precision neighbors around a double precision value.
fn bracket(exact: f64) -> (f32, f32) {
    let near = exact as f32;
    if f64::from(near) > exact {
        (near.next_down(), near)
    } else if f64::from(near) < exact {
        (near, near.next_up())
    } else {
        (near, near)
    }
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 20_000,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn nearest_matches_the_host(a in either(), b in either(), d in either()) {
        for (op, host) in [
            (Op::AddF, d + a),
            (Op::SubF, d - a),
            (Op::MulF, a * b),
            (Op::DivF, a / b),
            (Op::MaddF, a.mul_add(b, d)),
            (Op::MsubF, (-a).mul_add(b, d)),
        ] {
            if comparable(host) && (host != 0.0 || matches!(op, Op::AddF | Op::SubF)) {
                prop_assert_eq!(value(op, NEAREST, [a, b, d]).to_bits(), host.to_bits(), "{:?}", op);
            }
        }
    }

    /// A product of two singles is exact in double precision.
    #[test]
    fn directed_products_bracket_the_exact_one(a in near_one(), b in near_one()) {
        let exact = f64::from(a) * f64::from(b);
        let (low, high) = bracket(exact);
        let toward_zero = if exact < 0.0 { high } else { low };
        for (rm, expected) in [(DOWN, low), (UP, high), (ZERO, toward_zero)] {
            let (bits, flags) = run(Op::MulF, rm, [a.to_bits(), b.to_bits(), 0]);
            prop_assert_eq!(f32::from_bits(bits), expected);
            prop_assert_eq!(flags, if low == high { 0 } else { FX });
        }
    }

    #[test]
    fn tiny_products_become_zero(a in small(), b in small()) {
        let exact = f64::from(a) * f64::from(b);
        for rm in [NEAREST, UP, DOWN, ZERO] {
            let (bits, flags) = run(Op::MulF, rm, [a.to_bits(), b.to_bits(), 0]);
            prop_assert_eq!((bits & 0x7FFF_FFFF, flags), (0, FU | FX));
            prop_assert_eq!(bits >> 31 != 0, exact.is_sign_negative());
        }
    }

    #[test]
    fn integers_match_the_host(n in any::<u32>()) {
        prop_assert_eq!(run(Op::Itof, NEAREST, [n, 0, 0]).0, (n as i32 as f32).to_bits());
        prop_assert_eq!(run(Op::Utof, NEAREST, [n, 0, 0]).0, (n as f32).to_bits());
    }

    /// Casts of the host truncate and saturate, and give zero for a NaN, as FTOIZ and FTOUZ do.
    #[test]
    fn truncation_matches_the_host(bits in any::<u32>(), x in near_one()) {
        for x in [f32::from_bits(bits), x] {
            prop_assert_eq!(run(Op::Ftoiz, UP, [x.to_bits(), 0, 0]).0, x as i32 as u32);
            prop_assert_eq!(run(Op::Ftouz, UP, [x.to_bits(), 0, 0]).0, x as u32);
            prop_assert_eq!(
                run(Op::Ftoi, NEAREST, [x.to_bits(), 0, 0]).0,
                flushed(x).round_ties_even() as i32 as u32
            );
        }
    }

    #[test]
    fn q31_matches_double_precision(x in near_one(), scale in -60i32..60, n in any::<i32>()) {
        let factor = f64::powi(2.0, scale);
        let units = f64::from(x) / factor * f64::powi(2.0, 31);
        prop_assert_eq!(
            run(Op::Ftoq31, NEAREST, [x.to_bits(), scale as u32, 0]).0,
            units.round_ties_even() as i32 as u32
        );
        prop_assert_eq!(
            run(Op::Ftoq31z, NEAREST, [x.to_bits(), scale as u32, 0]).0,
            units as i32 as u32
        );
        let fraction = f64::from(n) * f64::powi(2.0, -31) * factor;
        prop_assert_eq!(
            run(Op::Q31tof, NEAREST, [n as u32, scale as u32, 0]).0,
            (fraction as f32).to_bits()
        );
    }

    #[test]
    fn compare_matches_the_host(a in any::<u32>(), b in any::<u32>(), same in any::<bool>()) {
        let b = if same { a } else { b };
        let (x, y) = (f32::from_bits(a), f32::from_bits(b));
        let relation = match x.partial_cmp(&y) {
            Some(order) => 1 << (order as i8 + 1),
            None => 8,
        };
        prop_assert_eq!(run(Op::CmpF, NEAREST, [a, b, 0]).0 & 0xF, relation);
    }

    /// The accuracy that the architecture promises for the seed.
    #[test]
    fn seed_is_within_the_bound(x in normal()) {
        let x = x.abs();
        let seed = f64::from(value(Op::QseedF, NEAREST, [x, 0.0, 0.0]));
        let error = (seed * f64::from(x).sqrt() - 1.0).abs();
        prop_assert!(error <= f64::powi(2.0, -7) * 0.99, "{} {}", x, error);
    }
}

fn flushed(x: f32) -> f32 {
    if x.is_subnormal() { 0.0 } else { x }
}

/// Every half precision number against its definition, and back.
#[test]
fn all_half_precision_numbers() {
    for half in 0..=0xFFFFu32 {
        let (exponent, fraction) = (half >> 10 & 0x1F, half & 0x3FF);
        let (single, _) = run(Op::Hptof, NEAREST, [half, 0, 0]);
        if exponent < 31 {
            let scaled = if exponent == 0 {
                fraction as f32 * f32::powi(2.0, -24)
            } else {
                (1024 + fraction) as f32 * f32::powi(2.0, exponent as i32 - 25)
            };
            let sign = if half & 0x8000 == 0 { 1.0 } else { -1.0 };
            assert_eq!(single, (sign * scaled).to_bits(), "{half:04x}");
        }
        let (back, _) = run(Op::Ftohp, NEAREST, [single, 0, 0]);
        assert_eq!(back, half);
    }
}
