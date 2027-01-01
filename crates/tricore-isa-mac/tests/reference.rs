//! Random operands against a second model. It works from the assembler text and computes each
//! exact result in units of the result's last place, with floor division for truncation.

mod common;

use common::{operations, registers, run};
use proptest::prelude::*;
use proptest::sample::select;

const TWO: i128 = 2;

fn signed(value: u32) -> i128 {
    i128::from(value as i32)
}

fn half(value: u32, which: char) -> i128 {
    let value = signed(value).rem_euclid(TWO.pow(32));
    let half = match which {
        'u' => value / 65536,
        _ => value % 65536,
    };
    if half >= 32768 { half - 65536 } else { half }
}

/// A Q31 product of halfwords with the largest positive value as its limit.
fn q31(a: i128, b: i128, n: u32) -> i128 {
    let product = a * b * TWO.pow(n);
    if product == TWO.pow(31) {
        product - 1
    } else {
        product
    }
}

struct Expected {
    value: u64,
    v: bool,
    av: bool,
}

/// Limits `exact` to `bits` and derives the flags from its two's complement digits.
fn lane(exact: i128, bits: u32, unsigned: bool, saturate: bool) -> Expected {
    let span = TWO.pow(bits);
    let (min, max) = if unsigned {
        (0, span - 1)
    } else {
        (-span / 2, span / 2 - 1)
    };
    let v = !(min..=max).contains(&exact);
    let kept = match (saturate, exact < min, exact > max) {
        (true, true, _) => min,
        (true, _, true) => max,
        _ => exact,
    };
    // The top two digits differ in the second and third quarter of the number range.
    let quarter = exact.rem_euclid(span) / (span / 4);
    Expected {
        value: kept.rem_euclid(span) as u64,
        v,
        av: quarter == 1 || quarter == 2,
    }
}

fn model(text: &str, accumulator: u64, a: u32, b: u32) -> Expected {
    let (mnemonic, operands) = text.split_once(' ').unwrap();
    let (stem, kind) = mnemonic.split_once('.').unwrap_or((mnemonic, ""));
    let operands: Vec<&str> = operands.split(',').collect();
    let wide = operands[0].starts_with("%e");

    let (high_sign, low_sign, rest) = [
        ("maddsu", 1, -1),
        ("msubad", -1, 1),
        ("madd", 1, 1),
        ("msub", -1, -1),
        ("mul", 1, 1),
    ]
    .iter()
    .find_map(|&(base, high, low)| Some((high, low, stem.strip_prefix(base)?)))
    .unwrap();
    let load = stem.starts_with("mul");
    let saturate = rest.ends_with('s');
    let round = rest.starts_with('r');
    let bits = if wide { 64 } else { 32 };
    let accumulator = if load { 0 } else { accumulator };
    let acc_low = signed(accumulator as u32);
    let acc_high = signed((accumulator >> 32) as u32);
    let acc_wide = i128::from(accumulator as i64);

    match kind {
        "" => {
            let base = if wide { acc_wide } else { acc_low };
            let exact = base + high_sign * signed(a) * signed(b);
            lane(exact, bits, false, saturate)
        }
        "u" => {
            let base = if wide {
                i128::from(accumulator)
            } else {
                i128::from(accumulator as u32)
            };
            let exact = base + high_sign * i128::from(a) * i128::from(b);
            lane(exact, bits, true, saturate)
        }
        "q" => {
            let n: u32 = operands.last().unwrap().parse().unwrap();
            let factors = &operands[operands.len() - 3..];
            let part = |name: &str| name.chars().last().filter(|c| "ul".contains(*c));
            // The product, and how many of its units make one unit of the accumulator.
            let (product, unit) = match (part(factors[0]), part(factors[1])) {
                (None, None) => (signed(a) * signed(b) * TWO.pow(n), TWO.pow(32)),
                (None, Some(y)) => (signed(a) * half(b, y) * TWO.pow(n), TWO.pow(16)),
                (Some(x), Some(y)) => {
                    let product = q31(half(a, x), half(b, y), n);
                    (product * if wide { 65536 } else { 1 }, 1)
                }
                _ => unreachable!(),
            };
            let (base, unit) = if wide { (acc_wide, 1) } else { (acc_low, unit) };
            let exact = (base * unit + high_sign * product).div_euclid(unit);
            if round {
                rounded(exact, load, saturate, 65536)
            } else {
                lane(exact, bits, false, saturate)
            }
        }
        "h" => {
            let n: u32 = operands.last().unwrap().parse().unwrap();
            let halves = &operands[operands.len() - 2][3..];
            let (x1, x0) = if halves == "uu" {
                ('l', 'u')
            } else {
                ('u', 'l')
            };
            let mut letters = halves.chars();
            let high = q31(half(a, x1), half(b, letters.next().unwrap()), n);
            let low = q31(half(a, x0), half(b, letters.next().unwrap()), n);
            if rest.starts_with('m') {
                let sum = (high_sign * high + low_sign * low) * 65536;
                return lane(acc_wide + sum, 64, false, saturate);
            }
            let (base_high, base_low) = if operands[1].starts_with("%d2") {
                let acc = accumulator as u32;
                (half(acc, 'u') * 65536, half(acc, 'l') * 65536)
            } else {
                (acc_high, acc_low)
            };
            let high = base_high + high_sign * high;
            let low = base_low + low_sign * low;
            let (high, low, place) = if round {
                let round = |exact| rounded(exact, load, saturate, 1);
                (round(high), round(low), 65536)
            } else {
                let word = |exact| lane(exact, 32, false, saturate);
                (word(high), word(low), TWO.pow(32) as u64)
            };
            Expected {
                value: high.value * place + low.value,
                v: high.v || low.v,
                av: high.av || low.av,
            }
        }
        _ => unreachable!(),
    }
}

/// The upper halfword of a rounded word, times `place`.
fn rounded(exact: i128, load: bool, saturate: bool, place: u64) -> Expected {
    // MULR keeps the limited product of -1 and -1 without rounding.
    let exact = if load && exact == TWO.pow(31) - 1 {
        exact
    } else {
        exact + 32768
    };
    let word = lane(exact, 32, false, saturate);
    Expected {
        value: word.value / 65536 * place,
        ..word
    }
}

/// Words with halves at the limits of their range, mixed with arbitrary ones.
fn word() -> impl Strategy<Value = u32> {
    let edge = || select(vec![0u32, 1, 0x7FFF, 0x8000, 0x8001, 0xFFFF, 0x4000]);
    prop_oneof![
        any::<u32>(),
        (edge(), edge()).prop_map(|(high, low)| high << 16 | low)
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 400,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn every_operation_matches_the_reference(
        high in word(), low in word(), a in word(), b in word()
    ) {
        let accumulator = u64::from(high) << 32 | u64::from(low);
        for (text, (op, operands)) in operations() {
            if operands.n > 1 || text.starts_with("mulms.h") {
                continue;
            }
            let mut regs = registers(accumulator, a, b);
            run(op, &operands, &mut regs).unwrap();
            let expected = model(&text, accumulator, a, b);
            let value = if text.contains("%e0,") { regs.e(0) } else { u64::from(regs.d[0]) };
            prop_assert_eq!(
                (value, regs.psw.v(), regs.psw.av()),
                (expected.value, expected.v, expected.av),
                "{} acc={:x} a={:x} b={:x}", text, accumulator, a, b
            );
        }
    }
}
