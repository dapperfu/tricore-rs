//! Properties against reference arithmetic that shares no method with the implementation.
mod common;

use common::{NoEnv, binary, flags, regs, run, run_word, unary};
use proptest::prelude::*;
use tricore_base::{Regs, Trap};
use tricore_isa_bits::{decode, disassemble, execute};

/// Values near the limits are as likely as the others.
fn word() -> impl Strategy<Value = u32> {
    prop_oneof![
        any::<u32>(),
        (-4i32..4).prop_map(|n| n as u32),
        (0u32..32).prop_map(|n| 1 << n),
        (0u32..32).prop_map(|n| u32::MAX << n),
        (0i32..4).prop_map(|n| (i32::MAX - n) as u32),
    ]
}

/// Quotient and remainder after an initialization, `steps` steps and the adjustment.
fn step_division(suffix: &str, steps: usize, n: u32, d: u32) -> (u32, u32) {
    let mut r = regs(&[(3, n), (4, d)]);
    run(&format!("dvinit{suffix} %e2,%d3,%d4"), &mut r).unwrap();
    let signed = !suffix.ends_with('u');
    // dvstep %e2,%e2,%d4 or dvstep.u %e2,%e2,%d4
    let step = if signed { 0x22F0_406B } else { 0x22E0_406B };
    for _ in 0..steps {
        run_word(step, &mut r).unwrap();
    }
    if signed {
        // dvadj %e2,%e2,%d4
        run_word(0x22D0_406B, &mut r).unwrap();
    }
    (r.d[2], r.d[3])
}

fn signed_reference(n: i32, d: i32) -> (u32, u32) {
    let (n, d) = (i64::from(n), i64::from(d));
    ((n / d) as u32, (n % d) as u32)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 2000,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn signed_division(n in word(), d in word()) {
        prop_assume!(d != 0 && (n as i32, d as i32) != (i32::MIN, -1));
        let expected = signed_reference(n as i32, d as i32);
        prop_assert_eq!(step_division("", 4, n, d), expected);
        let (half, byte) = (n as i16, n as i8);
        if (half, d as i32) != (i16::MIN, -1) {
            let expected = signed_reference(half.into(), d as i32);
            prop_assert_eq!(step_division(".h", 2, half as u32, d), expected);
        }
        if (byte, d as i32) != (i8::MIN, -1) {
            let expected = signed_reference(byte.into(), d as i32);
            prop_assert_eq!(step_division(".b", 1, byte as u32, d), expected);
        }
        let mut r = regs(&[(3, n), (4, d)]);
        run("div %e2,%d3,%d4", &mut r).unwrap();
        prop_assert_eq!((r.d[2], r.d[3], flags(&r)), (expected.0, expected.1, 0));
    }

    #[test]
    fn unsigned_division(n in word(), d in word()) {
        prop_assume!(d != 0);
        prop_assert_eq!(step_division(".u", 4, n, d), (n / d, n % d));
        let (half, byte) = (n & 0xFFFF, n & 0xFF);
        prop_assert_eq!(step_division(".hu", 2, half, d), (half / d, half % d));
        prop_assert_eq!(step_division(".bu", 1, byte, d), (byte / d, byte % d));
        let mut r = regs(&[(3, n), (4, d)]);
        run("div.u %e2,%d3,%d4", &mut r).unwrap();
        prop_assert_eq!((r.d[2], r.d[3], flags(&r)), (n / d, n % d, 0));
    }

    /// A shift is a multiplication or a division that rounds down.
    #[test]
    fn shifts(value in word(), count in -32i32..32) {
        let (factor, divisor) = if count >= 0 {
            (1i128 << count, 1)
        } else {
            (1, 1i128 << -count)
        };
        let exact = (i128::from(value as i32) * factor).div_euclid(divisor);
        let logical = (i128::from(value) * factor).div_euclid(divisor);
        prop_assert_eq!(binary("sh", value, count as u32), logical as u32);

        let mut r = regs(&[(3, value), (4, count as u32)]);
        run("sha %d2,%d3,%d4", &mut r).unwrap();
        prop_assert_eq!(r.d[2], exact as u32);
        let overflow = exact != i128::from(exact as i32);
        let quarter = (exact as u32) >> 30;
        prop_assert_eq!((r.psw.v(), r.psw.av()), (overflow, quarter == 1 || quarter == 2));
        let lost = if count >= 0 {
            logical >> 32 != 0
        } else {
            i128::from(value) % divisor != 0
        };
        prop_assert_eq!(r.psw.c(), lost);
        let saturated = exact.clamp(i32::MIN.into(), i32::MAX.into());
        prop_assert_eq!(binary("shas", value, count as u32), saturated as u32);
    }

    /// Fields, bit by bit.
    #[test]
    fn fields(a in word(), b in word(), pos in 0u32..32, width in 0u32..32) {
        let width = width.min(32 - pos);
        let field = |bit: u32| (pos..pos + width).contains(&bit);
        let build = |f: &dyn Fn(u32) -> u32| (0..32).map(|i| (f(i) & 1) << i).sum::<u32>();
        let mut r = regs(&[(3, a), (6, b), (4, pos), (5, width)]);

        run("extr.u %d2,%d3,%e4", &mut r).unwrap();
        prop_assert_eq!(r.d[2], build(&|i| if i < width { a >> (pos + i) } else { 0 }));
        run("insert %d2,%d3,%d6,%e4", &mut r).unwrap();
        prop_assert_eq!(r.d[2], build(&|i| if field(i) { b >> (i - pos) } else { a >> i }));
        if width > 0 {
            run("extr %d2,%d3,%e4", &mut r).unwrap();
            prop_assert_eq!(r.d[2], build(&|i| a >> (pos + i.min(width - 1))));
        }
    }

    #[test]
    fn split_undoes_merge(odd in any::<u16>(), even in any::<u16>()) {
        let merged = binary("bmerge", odd.into(), even.into());
        for i in 0..16 {
            prop_assert_eq!(merged >> (2 * i) & 3, u32::from(odd >> i & 1) * 2 + u32::from(even >> i & 1));
        }
        let mut r = regs(&[(3, merged)]);
        run("bsplit %e2,%d3", &mut r).unwrap();
        prop_assert_eq!((r.d[2], r.d[3]), (even.into(), odd.into()));
    }

    #[test]
    fn leading_signs(value in word()) {
        let same = (0..31).rev().take_while(|i| value >> i & 1 == value >> 31).count();
        prop_assert_eq!(unary("cls", value), same as u32);
    }

    /// Pack rounds like the conversion of the host from double to single precision.
    #[test]
    fn pack_rounds_to_nearest_even(mantissa in word(), exponent in -127i32..127) {
        let mantissa = mantissa | 1 << 31;
        let exact = f64::from(mantissa) * 2f64.powi(exponent - 30);
        let mut r = regs(&[(4, mantissa), (5, exponent as u32)]);
        run_word(0x2400_036B, &mut r).unwrap();
        prop_assert_eq!(r.d[2], (exact as f32).to_bits());
    }

    #[test]
    fn pack_undoes_unpack(value in any::<u32>()) {
        let mut r = regs(&[(3, value)]);
        run("unpack %e2,%d3", &mut r).unwrap();
        let (mantissa, exponent) = (r.d[2], r.d[3]);
        let exponent = if exponent == 255 { 255 } else { exponent.wrapping_sub(1) };
        let mut r = regs(&[(4, mantissa << 1), (5, exponent), (3, value)]);
        run_word(0x2400_036B, &mut r).unwrap();
        prop_assert_eq!(r.d[2], value);
    }

    /// No guest input causes a panic, and a trap leaves the registers as they were.
    #[test]
    fn any_word_is_safe(high in any::<u32>(), low in any::<u8>(), d in any::<[u32; 16]>()) {
        if let Some((op, o)) = decode(high << 8 | u32::from(low)) {
            prop_assert!(!disassemble(op, &o, 0).is_empty());
            let mut r = Regs { d, ..Regs::default() };
            let before = r.clone();
            match execute(op, &o, 4, &mut r, &mut NoEnv) {
                Ok(_) => {}
                Err(Trap::OPD | Trap::Unsupported(_)) => prop_assert_eq!(r, before),
                Err(other) => prop_assert!(false, "{:?}", other),
            }
        }
    }
}
