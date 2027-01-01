//! Special cases with results derived by hand. The NaN values and flag rules are those of the
//! TC1.6.2 architecture manual, volume 2, chapter 3.2. The crate comment lists the exceptions.
//! Nothing here is confirmed by hardware.

mod common;

use common::{DOWN, FS, NEAREST, UP, ZERO, run, step};
use tricore_base::{Operands, Regs};
use tricore_isa_fpu::{FI, FU, FV, FX, FZ, Op};

const ONE: u32 = 0x3F80_0000;
const TWO: u32 = 0x4000_0000;
const THREE: u32 = 0x4040_0000;
const MINUS: u32 = 1 << 31;
const INF: u32 = 0x7F80_0000;
const MAX: u32 = 0x7F7F_FFFF;
const MIN_NORMAL: u32 = 0x0080_0000;
const DENORMAL: u32 = 0x007F_FFFF;
const QNAN: u32 = 0x7FC1_2345;
const SNAN: u32 = 0x7F81_2345;
const QUIET_NAN: u32 = 0x7FC0_0000;
/// `2^-24`, half a unit in the last place of 1.
const HALF_ULP: u32 = 0x3380_0000;

/// One case: operation, rounding mode, D[a], D[b], D[d], result, exceptions.
type Case = (Op, u32, [u32; 3], u32, u32);

fn check(cases: &[Case]) {
    for &(op, rm, operands, value, flags) in cases {
        let (v, f) = run(op, rm, operands);
        assert_eq!(
            (v, f),
            (value, flags),
            "{op:?} rm {rm} {operands:08x?}: {v:08x} {f:08x}, expected {value:08x} {flags:08x}"
        );
    }
}

#[test]
fn operand_order() {
    check(&[
        (Op::AddF, 0, [ONE, 0, TWO], THREE, 0),
        (Op::SubF, 0, [ONE, 0, THREE], TWO, 0),
        (Op::DivF, 0, [THREE, TWO, 0], 0x3FC0_0000, 0),
        // 3 + 2 * 1 and 3 - 2 * 1
        (Op::MaddF, 0, [TWO, ONE, THREE], 0x40A0_0000, 0),
        (Op::MsubF, 0, [TWO, ONE, THREE], ONE, 0),
    ]);
}

#[test]
fn nan_results() {
    check(&[
        (Op::AddF, 0, [QNAN, 0, ONE], QUIET_NAN, 0),
        (Op::AddF, 0, [ONE, 0, SNAN], QUIET_NAN, FI),
        (Op::AddF, 0, [INF | MINUS, 0, INF], 0x7FC0_0001, FI),
        (Op::SubF, 0, [INF, 0, INF], 0x7FC0_0001, FI),
        (Op::SubF, 0, [INF | MINUS, 0, INF], INF, 0),
        (Op::MulF, 0, [INF, MINUS, 0], 0x7FC0_0002, FI),
        (Op::MulF, 0, [INF, DENORMAL, 0], 0x7FC0_0002, FI),
        (Op::MulF, 0, [QNAN | MINUS, ONE, 0], QUIET_NAN, 0),
        (Op::DivF, 0, [0, MINUS, 0], 0x7FC0_0008, FI),
        (Op::DivF, 0, [INF, INF, 0], 0x7FC0_0008, FI),
        (Op::MaddF, 0, [INF, 0, ONE], 0x7FC0_0002, FI),
        (Op::MaddF, 0, [INF, 0, QNAN], QUIET_NAN, 0),
        (Op::MaddF, 0, [INF, ONE, INF | MINUS], 0x7FC0_0001, FI),
        (Op::MsubF, 0, [INF, ONE, INF], 0x7FC0_0001, FI),
        (Op::MsubF, 0, [INF, ONE, INF | MINUS], INF | MINUS, 0),
        (Op::QseedF, 0, [ONE | MINUS, 0, 0], 0x7FC0_0004, FI),
        (Op::QseedF, 0, [SNAN, 0, 0], QUIET_NAN, FI),
    ]);
}

#[test]
fn infinities_and_zero_division() {
    check(&[
        (Op::DivF, 0, [ONE | MINUS, 0, 0], INF | MINUS, FZ),
        (Op::DivF, 0, [ONE, DENORMAL | MINUS, 0], INF | MINUS, FZ),
        (Op::DivF, 0, [INF, 0, 0], INF, 0),
        (Op::DivF, 0, [ONE | MINUS, INF, 0], MINUS, 0),
        (Op::MaddF, 0, [ONE, ONE, INF | MINUS], INF | MINUS, 0),
        (Op::QseedF, 0, [INF, 0, 0], 0, 0),
        (Op::QseedF, 0, [0, 0, 0], INF, 0),
        (Op::QseedF, 0, [DENORMAL | MINUS, 0, 0], INF | MINUS, 0),
    ]);
}

#[test]
fn zero_signs() {
    check(&[
        (Op::AddF, NEAREST, [MINUS, 0, MINUS], MINUS, 0),
        (Op::AddF, NEAREST, [MINUS, 0, 0], 0, 0),
        (Op::AddF, DOWN, [MINUS, 0, 0], MINUS, 0),
        (Op::SubF, UP, [ONE, 0, ONE], 0, 0),
        (Op::SubF, DOWN, [ONE, 0, ONE], MINUS, 0),
        (Op::MulF, NEAREST, [MINUS, ONE, 0], MINUS, 0),
        (Op::MsubF, DOWN, [ONE, ONE, ONE], MINUS, 0),
        (Op::MsubF, NEAREST, [0, ONE, MINUS], MINUS, 0),
    ]);
}

#[test]
fn ties_and_directed_rounding() {
    let sum = |rm, x, y, value| (Op::AddF, rm, [y, 0, x], value, FX);
    check(&[
        // 1 + 2^-24 is a tie to even; (1 + 2^-23) + 2^-24 goes up to even.
        sum(NEAREST, ONE, HALF_ULP, ONE),
        sum(NEAREST, ONE + 1, HALF_ULP, ONE + 2),
        sum(NEAREST, ONE, HALF_ULP + 1, ONE + 1),
        sum(UP, ONE, 1 << 24, ONE + 1),
        sum(DOWN, ONE, 1 << 24, ONE),
        sum(ZERO, ONE, 1 << 24, ONE),
        sum(DOWN, ONE, 1 << 24 | MINUS, ONE - 1),
        sum(ZERO, ONE, 1 << 24 | MINUS, ONE - 1),
        sum(UP, ONE | MINUS, 1 << 24 | MINUS, ONE | MINUS),
        sum(DOWN, ONE | MINUS, 1 << 24 | MINUS, (ONE + 1) | MINUS),
        // 1 / 3 = 0.0101.. lies between 3EAAAAAA and 3EAAAAAB, nearer to the latter.
        (Op::DivF, NEAREST, [ONE, THREE, 0], 0x3EAA_AAAB, FX),
        (Op::DivF, ZERO, [ONE, THREE, 0], 0x3EAA_AAAA, FX),
        (Op::DivF, UP, [ONE | MINUS, THREE, 0], 0xBEAA_AAAA, FX),
        (Op::DivF, DOWN, [ONE | MINUS, THREE, 0], 0xBEAA_AAAB, FX),
    ]);
}

#[test]
fn fused_operations_round_once() {
    // (1 + 2^-12)^2 = 1 + 2^-11 + 2^-24. A separate product would lose the last term.
    let x = 0x3F80_0800;
    check(&[
        (Op::MulF, 0, [x, x, 0], 0x3F80_1000, FX),
        (Op::MaddF, 0, [x, x, 0xBF80_1000], HALF_ULP, 0),
        (Op::MsubF, 0, [x, x, 0x3F80_1000], HALF_ULP | MINUS, 0),
        // The product 2^-126 * 2^-24 alone would be tiny; the sum is not.
        (
            Op::MaddF,
            UP,
            [MIN_NORMAL, HALF_ULP, MIN_NORMAL],
            MIN_NORMAL + 1,
            FX,
        ),
    ]);
}

#[test]
fn overflow_follows_the_rounding_mode() {
    let double = |rm, sign, value| (Op::AddF, rm, [MAX | sign, 0, MAX | sign], value, FV | FX);
    check(&[
        double(NEAREST, 0, INF),
        double(UP, 0, INF),
        double(DOWN, 0, MAX),
        double(ZERO, 0, MAX),
        double(NEAREST, MINUS, INF | MINUS),
        double(UP, MINUS, MAX | MINUS),
        double(DOWN, MINUS, INF | MINUS),
        double(ZERO, MINUS, MAX | MINUS),
    ]);
}

#[test]
fn denormals_become_zero() {
    check(&[
        (Op::AddF, 0, [DENORMAL, 0, DENORMAL], 0, 0),
        (Op::AddF, 0, [DENORMAL | MINUS, 0, ONE], ONE, 0),
        (Op::MulF, 0, [DENORMAL | MINUS, MAX, 0], MINUS, 0),
        // 1.5 * 2^-126 - 2^-126 = 2^-127 is exact in IEEE 754 and tiny here.
        (Op::SubF, 0, [MIN_NORMAL, 0, 0x00C0_0000], 0, FU | FX),
        (Op::MulF, UP, [MIN_NORMAL, 0x3F00_0000, 0], 0, FU | FX),
        (
            Op::MulF,
            0,
            [MIN_NORMAL | MINUS, MIN_NORMAL, 0],
            MINUS,
            FU | FX,
        ),
        // 2^-126 * (1 - 2^-24) is tiny before rounding, although it would round to 2^-126.
        (Op::MulF, 0, [MIN_NORMAL, ONE - 1, 0], 0, FU | FX),
        (Op::Ftoi, UP, [DENORMAL, 0, 0], 0, 0),
    ]);
}

#[test]
fn compare_bits() {
    check(&[
        (Op::CmpF, 0, [ONE, TWO, 0], 0x01, 0),
        (Op::CmpF, 0, [ONE, ONE, 0], 0x02, 0),
        (Op::CmpF, 0, [0, MINUS, 0], 0x02, 0),
        (Op::CmpF, 0, [ONE, TWO | MINUS, 0], 0x04, 0),
        (Op::CmpF, 0, [TWO | MINUS, ONE | MINUS, 0], 0x01, 0),
        (Op::CmpF, 0, [INF, MAX, 0], 0x04, 0),
        (Op::CmpF, 0, [QNAN, ONE, 0], 0x08, 0),
        (Op::CmpF, 0, [DENORMAL, SNAN, 0], 0x18, FI),
        (Op::CmpF, 0, [1, 2, 0], 0x31, 0),
        (Op::CmpF, 0, [1, 0, 0], 0x14, 0),
        (Op::CmpF, 0, [0, 1 | MINUS, 0], 0x24, 0),
    ]);
}

#[test]
fn integers_to_float() {
    check(&[
        (Op::Itof, 0, [0, 0, 0], 0, 0),
        (Op::Itof, 0, [u32::MAX, 0, 0], ONE | MINUS, 0),
        (Op::Itof, 0, [MINUS, 0, 0], 0xCF00_0000, 0),
        (Op::Itof, NEAREST, [0x7FFF_FFFF, 0, 0], 0x4F00_0000, FX),
        (Op::Itof, ZERO, [0x7FFF_FFFF, 0, 0], 0x4EFF_FFFF, FX),
        // 2^24 + 1 is a tie.
        (Op::Itof, NEAREST, [0x0100_0001, 0, 0], 0x4B80_0000, FX),
        (Op::Itof, UP, [0x0100_0001, 0, 0], 0x4B80_0001, FX),
        (Op::Utof, 0, [MINUS, 0, 0], 0x4F00_0000, 0),
        (Op::Utof, NEAREST, [u32::MAX, 0, 0], 0x4F80_0000, FX),
        (Op::Utof, DOWN, [u32::MAX, 0, 0], 0x4F7F_FFFF, FX),
    ]);
}

#[test]
fn float_to_integers() {
    let (x1_5, x2_5) = (0x3FC0_0000, 0x4020_0000);
    check(&[
        (Op::Ftoi, NEAREST, [x1_5, 0, 0], 2, FX),
        (Op::Ftoi, NEAREST, [x2_5, 0, 0], 2, FX),
        (Op::Ftoi, UP, [x2_5, 0, 0], 3, FX),
        (Op::Ftoi, DOWN, [x2_5 | MINUS, 0, 0], -3i32 as u32, FX),
        (Op::Ftoi, ZERO, [x2_5 | MINUS, 0, 0], -2i32 as u32, FX),
        (Op::Ftoiz, UP, [x2_5, 0, 0], 2, FX),
        (Op::Ftoiz, DOWN, [x2_5 | MINUS, 0, 0], -2i32 as u32, FX),
        (Op::Ftoi, 0, [0x4EFF_FFFF, 0, 0], 0x7FFF_FF80, 0),
        (Op::Ftoi, 0, [0x4F00_0000, 0, 0], 0x7FFF_FFFF, FI),
        (Op::Ftoi, 0, [0xCF00_0000, 0, 0], 0x8000_0000, 0),
        (Op::Ftoi, 0, [0xCF00_0001, 0, 0], 0x8000_0000, FI),
        (Op::Ftoi, 0, [INF, 0, 0], 0x7FFF_FFFF, FI),
        // With PSW.RM for the rounding, FI hides FX. The versions that truncate set both.
        (Op::Ftoi, ZERO, [INF | MINUS, 0, 0], 0x8000_0000, FI),
        (Op::Ftoiz, 0, [INF | MINUS, 0, 0], 0x8000_0000, FI | FX),
        (Op::Ftoi, 0, [QNAN, 0, 0], 0, FI),
        (Op::Ftou, NEAREST, [x1_5, 0, 0], 2, FX),
        (Op::Ftouz, UP, [x1_5, 0, 0], 1, FX),
        (Op::Ftou, 0, [0x4F7F_FFFF, 0, 0], 0xFFFF_FF00, 0),
        (Op::Ftou, 0, [0x4F80_0000, 0, 0], u32::MAX, FI),
        (Op::Ftou, 0, [ONE | MINUS, 0, 0], 0, FI),
        (Op::Ftouz, 0, [0xBE80_0000, 0, 0], 0, FI | FX),
        (Op::Ftou, 0, [MINUS, 0, 0], 0, 0),
        (Op::Ftouz, 0, [QNAN, 0, 0], 0, FI | FX),
    ]);
}

#[test]
fn q31_conversions() {
    check(&[
        (Op::Q31tof, 0, [0x4000_0000, 0, 0], 0x3F00_0000, 0),
        (Op::Q31tof, 0, [0x4000_0000, 1, 0], ONE, 0),
        // Only D[b][8:0] counts: FFFFFE01 is -511 as a whole and 1 in nine bits.
        (Op::Q31tof, 0, [0x4000_0000, 0xFFFF_FE01, 0], ONE, 0),
        (Op::Q31tof, 0, [0x8000_0000, 0x1FF, 0], 0xBF00_0000, 0),
        // -2^255 and 2^254 overflow, but Q31TOF never sets FV.
        (Op::Q31tof, 0, [0x8000_0000, 255, 0], INF | MINUS, FX),
        (Op::Q31tof, DOWN, [0x4000_0000, 255, 0], MAX, FX),
        (Op::Q31tof, 0, [1, 0x100, 0], 0, FU | FX),
        (Op::Ftoq31, 0, [0x3F00_0000, 0, 0], 0x4000_0000, 0),
        (Op::Ftoq31, 0, [ONE, 1, 0], 0x4000_0000, 0),
        (Op::Ftoq31, 0, [ONE, 0, 0], 0x7FFF_FFFF, FI),
        (Op::Ftoq31, 0, [ONE | MINUS, 0, 0], 0x8000_0000, 0),
        (Op::Ftoq31, 0, [0xBF80_0001, 0, 0], 0x8000_0000, FI),
        (Op::Ftoq31, 0, [QNAN, 0, 0], 0, FI),
        (Op::Ftoq31z, 0, [ONE, 0, 0], 0x7FFF_FFFF, FI | FX),
        (Op::Ftoq31z, 0, [ONE | MINUS, 0, 0], 0x8000_0000, 0),
        // 1.5 units of 2^-31
        (Op::Ftoq31, NEAREST, [0x3040_0000, 0, 0], 2, FX),
        (Op::Ftoq31z, UP, [0x3040_0000, 0, 0], 1, FX),
        // Far below one unit, with the longest possible shift.
        (Op::Ftoq31, UP, [MIN_NORMAL, 255, 0], 1, FX),
        (Op::Ftoq31, NEAREST, [MIN_NORMAL, 255, 0], 0, FX),
        // 2^-126 * 2^256
        (Op::Ftoq31, 0, [MIN_NORMAL, 0x100, 0], 0x7FFF_FFFF, FI),
    ]);
}

#[test]
fn half_precision() {
    check(&[
        (Op::Ftohp, 0, [ONE | MINUS, 0, 0], 0xBC00, 0),
        // 65504 is the largest number, 65520 the tie above it.
        (Op::Ftohp, 0, [0x477F_E000, 0, 0], 0x7BFF, 0),
        (Op::Ftohp, NEAREST, [0x477F_F000, 0, 0], 0x7C00, FV | FX),
        (Op::Ftohp, ZERO, [0x477F_F000, 0, 0], 0x7BFF, FX),
        (Op::Ftohp, ZERO, [0x4780_0000, 0, 0], 0x7BFF, FV | FX),
        (Op::Ftohp, 0, [INF | MINUS, 0, 0], 0xFC00, 0),
        // 2^-14, 2^-24, 2^-25
        (Op::Ftohp, 0, [0x3880_0000, 0, 0], 0x0400, 0),
        // FU needs a tiny result that is inexact too: 2^-24 and -2^-15 are exact denormals.
        (Op::Ftohp, 0, [0x3380_0000, 0, 0], 0x0001, 0),
        (Op::Ftohp, 0, [0xB800_0000, 0, 0], 0x8200, 0),
        (Op::Ftohp, NEAREST, [0x3300_0000, 0, 0], 0, FU | FX),
        (Op::Ftohp, UP, [0x3300_0000, 0, 0], 1, FU | FX),
        (Op::Ftohp, UP, [MIN_NORMAL, 0, 0], 1, FU | FX),
        (Op::Ftohp, 0, [0x7FC0_0045, 0, 0], 0x7E45, 0),
        (Op::Ftohp, 0, [0xFF80_0100, 0, 0], 0xFD00, FI),
        (Op::Hptof, 0, [0xFFFF_3C00, 0, 0], ONE, 0),
        (Op::Hptof, 0, [0x0001, 0, 0], 0x3380_0000, 0),
        (Op::Hptof, 0, [0x8000, 0, 0], MINUS, 0),
        (Op::Hptof, 0, [0xFC00, 0, 0], INF | MINUS, 0),
        (Op::Hptof, 0, [0x7E45, 0, 0], 0x7FC0_0045, 0),
        (Op::Hptof, 0, [0x7D00, 0, 0], 0x7FA0_0000, FI),
    ]);
}

#[test]
fn exceptions_are_sticky_except_fs() {
    let o = Operands {
        a: 1,
        b: 2,
        c: 3,
        ..Operands::default()
    };
    let mut regs = Regs::default();
    regs.d[1] = ONE;
    step(Op::DivF, &o, &mut regs);
    assert_eq!((regs.d[3], regs.psw.0), (INF, FS | FZ));
    regs.d[2] = TWO;
    step(Op::DivF, &o, &mut regs);
    assert_eq!((regs.d[3], regs.psw.0), (0x3F00_0000, FZ));
    regs.d[2] = THREE;
    step(Op::DivF, &o, &mut regs);
    assert_eq!(regs.psw.0, FS | FZ | FX);
}

#[test]
fn updfl_writes_only_masked_bits() {
    let o = Operands {
        a: 1,
        ..Operands::default()
    };
    let mut regs = Regs::default();
    regs.psw.0 = FS | FX | 0x0200_0B80;
    // Rounding mode 1, then clear all flags, then nothing without a mask.
    for (fields, psw) in [
        (0x0301, FS | FX | 0x0100_0B80),
        (0xFFFF_FC00, 0x0100_0B80),
        (0x00FF, 0x0100_0B80),
        (0x8080, FS | 0x0100_0B80),
    ] {
        regs.d[1] = fields;
        let before = regs.d;
        step(Op::Updfl, &o, &mut regs);
        assert_eq!((regs.psw.0, regs.d), (psw, before), "{fields:08x}");
    }
}
