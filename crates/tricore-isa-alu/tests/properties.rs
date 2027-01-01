//! Random operands against reference formulas in wide integers.

mod common;

use common::{NoEnv, run};
use proptest::prelude::*;
use tricore_base::Regs;
use tricore_isa_alu::{decode, disassemble, execute};

const C: u32 = 1 << 31;
const V: u32 = 1 << 30;
const SV: u32 = 1 << 29;
const AV: u32 = 1 << 28;
const SAV: u32 = 1 << 27;

/// `op %d3,%d1,%d2` of the RR format.
const fn rr(op2: u32) -> u32 {
    0x3000_210B | op2 << 20
}

/// Result and flags of an RR instruction.
fn eval(op2: u32, a: u32, b: u32, psw: u32) -> (u32, u32) {
    // ABS has only the second source.
    let word = match op2 {
        0x1C | 0x1D | 0x5C | 0x7C | 0x7D => rr(op2) & !0x0F00,
        _ => rr(op2),
    };
    let mut regs = Regs::default();
    (regs.d[1], regs.d[2], regs.psw.0) = (a, b, psw);
    run(word, &mut regs).expect("no trap");
    (regs.d[3], regs.psw.0)
}

/// Values near the limits are more frequent than in a uniform choice.
fn operand() -> impl Strategy<Value = u32> {
    let limits = prop::sample::select(vec![
        0u32,
        0x7FFF_FFFF,
        0x8000_0000,
        0x7FFF_8000,
        0x8000_7FFF,
        0x7F80_FF00,
        0x4000_4000,
        0xC0C0_BFBF,
    ]);
    prop_oneof![
        any::<u32>(),
        (limits, 0u32..3).prop_map(|(x, y)| x.wrapping_add(y).wrapping_sub(1)),
    ]
}

fn flags() -> impl Strategy<Value = u32> {
    (0u32..32).prop_map(|x| x << 27)
}

/// Flags after an operation with this exact result.
fn overflow_flags(exact: i128, fits: bool, psw: u32) -> u32 {
    let mut psw = psw & !(V | AV);
    if !fits {
        psw |= V | SV;
    }
    if (exact >> 31 & 1) != (exact >> 30 & 1) {
        psw |= AV | SAV;
    }
    psw
}

proptest! {
    #[test]
    fn signed_words(a in operand(), b in operand(), psw in flags()) {
        let (x, y) = (i128::from(a as i32), i128::from(b as i32));
        // Plain opcode, saturating opcode, exact result.
        let cases = [
            (0x00, 0x02, x + y),
            (0x08, 0x0A, x - y),
            (0x0E, 0x0F, if x > y { x - y } else { y - x }),
            (0x1C, 0x1D, if y >= 0 { y } else { -y }),
        ];
        for (plain, saturating, exact) in cases {
            let fits = i32::try_from(exact).is_ok();
            let after = overflow_flags(exact, fits, psw);
            let limit = if exact < 0 { i32::MIN } else { i32::MAX };
            let clipped = i32::try_from(exact).unwrap_or(limit);
            prop_assert_eq!(eval(plain, a, b, psw), (exact as u32, after));
            prop_assert_eq!(eval(saturating, a, b, psw), (clipped as u32, after));
        }
    }

    #[test]
    fn unsigned_words(a in operand(), b in operand(), psw in flags()) {
        let (x, y) = (i128::from(a), i128::from(b));
        for (op2, exact, clipped) in [
            (0x03, x + y, a.saturating_add(b)),
            (0x0B, x - y, a.saturating_sub(b)),
        ] {
            let fits = u32::try_from(exact).is_ok();
            let after = overflow_flags(exact, fits, psw);
            prop_assert_eq!(eval(op2, a, b, psw), (clipped, after));
        }
    }

    /// A lane behaves as the word operation on the lane moved to the top of a word.
    #[test]
    fn lanes_follow_the_word_operation(a in operand(), b in operand(), psw in flags()) {
        // Packed opcode, word opcode, lane size.
        let arithmetic = [
            (0x40, 0x00, 8), (0x48, 0x08, 8), (0x4E, 0x0E, 8), (0x5C, 0x1C, 8),
            (0x60, 0x00, 16), (0x62, 0x02, 16), (0x63, 0x03, 16), (0x68, 0x08, 16),
            (0x6A, 0x0A, 16), (0x6B, 0x0B, 16), (0x6E, 0x0E, 16), (0x6F, 0x0F, 16),
            (0x7C, 0x1C, 16), (0x7D, 0x1D, 16),
        ];
        let without_flags = [
            (0x58, 0x18, 8), (0x59, 0x19, 8), (0x5A, 0x1A, 8), (0x5B, 0x1B, 8),
            (0x78, 0x18, 16), (0x79, 0x19, 16), (0x7A, 0x1A, 16), (0x7B, 0x1B, 16),
            (0x50, 0x90, 8), (0x52, 0x92, 8), (0x53, 0x93, 8),
            (0x70, 0x90, 16), (0x72, 0x92, 16), (0x73, 0x93, 16),
        ];
        let groups = [(&arithmetic[..], psw & !(V | AV)), (&without_flags[..], psw)];
        for (cases, kept) in groups {
            for &(packed, word, bits) in cases {
                let (mut value, mut set) = (0, 0);
                for low in (0..32).step_by(bits) {
                    let top = |x: u32| x >> low << (32 - bits);
                    let (lane, lane_flags) = eval(word, top(a), top(b), 0);
                    value |= lane >> (32 - bits) << low;
                    set |= lane_flags;
                }
                prop_assert_eq!(eval(packed, a, b, psw), (value, kept | set), "op2 {:x}", packed);
            }
        }
    }

    #[test]
    fn carry_chains_are_64_bit_arithmetic(
        a in operand(), a_high in operand(), b in operand(), b_high in operand(),
    ) {
        let x = u64::from(a) | u64::from(a_high) << 32;
        let y = u64::from(b) | u64::from(b_high) << 32;
        let (sum, carry) = x.overflowing_add(y);
        let (difference, borrow) = x.overflowing_sub(y);
        let fits_sum = (x as i64).checked_add(y as i64).is_some();
        let fits_difference = (x as i64).checked_sub(y as i64).is_some();
        for (first, second, expected, carry, fits) in [
            (0x04, 0x05, sum, carry, fits_sum),
            (0x0C, 0x0D, difference, !borrow, fits_difference),
        ] {
            let (low, psw) = eval(first, a, b, 0);
            let (top, psw) = eval(second, a_high, b_high, psw);
            prop_assert_eq!(u64::from(low) | u64::from(top) << 32, expected);
            prop_assert_eq!(psw & C != 0, carry);
            prop_assert_eq!(psw & V == 0, fits);
        }
    }

    #[test]
    fn comparisons(a in operand(), b in operand(), old in any::<u32>(), same in any::<bool>()) {
        let b = if same { a } else { b };
        let (x, y) = (a as i32, b as i32);
        let hits = [a == b, a != b, x < y, a < b, x >= y, a >= b];
        for (i, hit) in (0u32..).zip(hits) {
            let hit = u32::from(hit);
            for (base, expected) in [
                (0x10, hit),
                (0x20, old & !1 | old & hit),
                (0x27, old | hit),
                (0x2F, old ^ hit),
                (0x37, old.wrapping_mul(2) + hit),
            ] {
                let mut regs = Regs::default();
                (regs.d[1], regs.d[2], regs.d[3]) = (a, b, old);
                run(rr(base + i), &mut regs).expect("no trap");
                prop_assert_eq!(regs.d[3], expected, "op2 {:x}", base + i);
                prop_assert_eq!(regs.psw.0, 0);
            }
        }
    }

    /// The step over pairs finds the first extreme of an array.
    #[test]
    fn indexed_search(
        pairs in prop::collection::vec(any::<u32>(), 1..20),
        ties in any::<bool>(),
    ) {
        let mask = if ties { 0x8003_8003 } else { u32::MAX };
        let pairs: Vec<u32> = pairs.iter().map(|x| x & mask).collect();
        let items: Vec<u16> = pairs.iter().flat_map(|x| [*x as u16, (*x >> 16) as u16]).collect();
        let first = |value: u16| items.iter().position(|x| *x == value).expect("present") as u32;
        let signed = || items.iter().map(|x| *x as i16);
        let cases = [
            (0x8, 0x7FFF, signed().min().expect("items") as u16),
            (0x9, 0xFFFF, *items.iter().min().expect("items")),
            (0xA, 0x8000, signed().max().expect("items") as u16),
            (0xB, 0x0000, *items.iter().max().expect("items")),
        ];
        for (op2, start, best) in cases {
            let mut regs = Regs::default();
            regs.d[5] = start;
            for pair in &pairs {
                regs.d[2] = *pair;
                // ixmin, ixmin.u, ixmax, ixmax.u %e4,%e4,%d2
                run(0x4400_206B | op2 << 20, &mut regs).expect("no trap");
            }
            prop_assert_eq!(regs.d[5], u32::from(best));
            // Values equal to the start value never replace the start index.
            let index = if u32::from(best) == start { 0 } else { first(best) };
            prop_assert_eq!(regs.d[4], index << 16 | items.len() as u32);
        }
    }

    #[test]
    fn any_word_is_safe(
        random in any::<u32>(),
        major in prop::sample::select(vec![
            0x0Bu32, 0x8B, 0x0F, 0x8F, 0x2B, 0xAB, 0x6B, 0x1B, 0x3B, 0x7B, 0x9B, 0xBB, 0xFB,
        ]),
        d in any::<[u32; 16]>(),
        psw in any::<u32>(),
    ) {
        let ours = random & !0xFF | major;
        for word in [random, ours, ours & !0x000F_0F00, random & 0xFFFE] {
            if let Some((op, o)) = decode(word) {
                prop_assert!(!disassemble(op, &o, 0).is_empty());
                let mut regs = Regs { d, ..Regs::default() };
                regs.psw.0 = psw;
                let _ = execute(op, &o, 4, &mut regs, &mut NoEnv);
                // Only the flags of PSW may change.
                prop_assert_eq!(regs.psw.0 << 5, psw << 5);
            }
        }
    }
}
