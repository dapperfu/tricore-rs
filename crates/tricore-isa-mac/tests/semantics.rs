//! Hand-calculated results and the conditions that stop an operation.

mod common;

use common::{operations, registers, run};
use tricore_base::{Flow, Trap};
use tricore_isa_mac::decode;

const V: u8 = 2;
const AV: u8 = 1;

/// Text, accumulator in E2, D4, D5, result in D0 or E0, flags.
type Case = (&'static str, u64, u32, u32, u64, u8);

/// Factors whose halfwords are all -1 in Q15.
const MINUS_ONE: u32 = 0x8000_8000;
const MIN: u32 = 0x8000_0000;
/// Halfwords 2, 3 and 5, 7, so each product of two halves is different.
const A: u32 = 0x0002_0003;
const B: u32 = 0x0005_0007;
/// 100 in both accumulator words.
const ACC: u64 = 0x0000_0064_0000_0064;

#[rustfmt::skip]
const INTEGER: &[Case] = &[
    ("mul %d0,%d4,%d5", 0, 0x1_0000, 0x8000, 0x8000_0000, V | AV),
    ("mul %d0,%d4,%d5", 0, 0xFFFF_FFFF, 0x7FFF_FFFF, 0x8000_0001, AV),
    ("muls %d0,%d4,%d5", 0, MIN, 0xFFFF_FFFF, 0x7FFF_FFFF, V | AV),
    ("muls %d0,%d4,%d5", 0, MIN, 2, 0x8000_0000, V),
    ("muls.u %d0,%d4,%d5", 0, 0x1_0000, 0x1_0000, 0xFFFF_FFFF, V),
    ("mul.u %e0,%d4,%d5", 0, 0xFFFF_FFFF, 0xFFFF_FFFF, 0xFFFF_FFFE_0000_0001, 0),
    ("mul.u %e0,%d4,%d5", 0, MIN, MIN, 0x4000_0000_0000_0000, AV),
    ("mul %e0,%d4,%d5", 0, 0xFFFF_FFFF, 2, 0xFFFF_FFFF_FFFF_FFFE, 0),
    ("mul %e0,%d4,%d5", 0, MIN, MIN, 0x4000_0000_0000_0000, AV),
    ("madd %d0,%d2,%d4,%d5", 0x7FFF_FFFF, 1, 1, 0x8000_0000, V | AV),
    ("madds %d0,%d2,%d4,%d5", 0x7FFF_FFFF, 1, 1, 0x7FFF_FFFF, V | AV),
    ("madd %e0,%e2,%d4,%d5", 0x7FFF_FFFF_FFFF_FFFF, 1, 1, 0x8000_0000_0000_0000, V | AV),
    ("madds %e0,%e2,%d4,%d5", 0x7FFF_FFFF_FFFF_FFFF, 1, 1, 0x7FFF_FFFF_FFFF_FFFF, V | AV),
    ("madd.u %e0,%e2,%d4,%d5", u64::MAX, 1, 1, 0, V),
    ("madds.u %e0,%e2,%d4,%d5", u64::MAX, 1, 1, u64::MAX, V),
    ("madds.u %d0,%d2,%d4,%d5", 0xFFFF_FFFF, 1, 1, 0xFFFF_FFFF, V),
    ("msub %d0,%d2,%d4,%d5", 5, 2, 3, 0xFFFF_FFFF, 0),
    ("msubs %d0,%d2,%d4,%d5", 0x8000_0000, 1, 1, 0x8000_0000, V | AV),
    ("msub.u %e0,%e2,%d4,%d5", 0, 1, 1, u64::MAX, V),
    ("msubs.u %e0,%e2,%d4,%d5", 0, 1, 1, 0, V),
    ("msubs.u %d0,%d2,%d4,%d5", 5, 2, 3, 0, V),
];

#[rustfmt::skip]
const PACKED: &[Case] = &[
    ("mul.h %e0,%d4,%d5ll,0", 0, A, B, 0x0000_000E_0000_0015, 0),
    ("mul.h %e0,%d4,%d5lu,0", 0, A, B, 0x0000_000E_0000_000F, 0),
    ("mul.h %e0,%d4,%d5ul,0", 0, A, B, 0x0000_000A_0000_0015, 0),
    ("mul.h %e0,%d4,%d5uu,0", 0, A, B, 0x0000_000F_0000_000A, 0),
    ("mul.h %e0,%d4,%d5ul,1", 0, A, B, 0x0000_0014_0000_002A, 0),
    ("mul.h %e0,%d4,%d5ul,1", 0, MINUS_ONE, MINUS_ONE, 0x7FFF_FFFF_7FFF_FFFF, AV),
    ("mul.h %e0,%d4,%d5ul,0", 0, MINUS_ONE, MINUS_ONE, 0x4000_0000_4000_0000, AV),
    ("mulm.h %e0,%d4,%d5ul,0", 0, A, B, 0x001F_0000, 0),
    ("mulm.h %e0,%d4,%d5ul,1", 0, MINUS_ONE, MINUS_ONE, 0x0000_FFFF_FFFE_0000, 0),
    ("mulr.h %d0,%d4,%d5ul,1", 0, MINUS_ONE, MINUS_ONE, 0x7FFF_7FFF, AV),
    ("mulr.h %d0,%d4,%d5ul,0", 0, MINUS_ONE, MINUS_ONE, 0x4000_4000, AV),
    ("mulr.h %d0,%d4,%d5ul,0", 0, 0x0001_0003, 0x8000_4000, 0x0000_0001, 0),
    ("madd.h %e0,%e2,%d4,%d5ul,0", 0x7FFF_FFFF_0000_0001, 0x1_0001, 0x1_0001, 0x8000_0000_0000_0002, V | AV),
    ("madds.h %e0,%e2,%d4,%d5ul,0", 0x7FFF_FFFF_0000_0001, 0x1_0001, 0x1_0001, 0x7FFF_FFFF_0000_0002, V | AV),
    ("msub.h %e0,%e2,%d4,%d5ul,0", ACC, A, B, 0x0000_005A_0000_004F, 0),
    ("maddsu.h %e0,%e2,%d4,%d5ul,0", ACC, A, B, 0x0000_006E_0000_004F, 0),
    ("msubad.h %e0,%e2,%d4,%d5ul,0", ACC, A, B, 0x0000_005A_0000_0079, 0),
    ("maddm.h %e0,%e2,%d4,%d5ul,0", 0, A, B, 0x001F_0000, 0),
    ("msubm.h %e0,%e2,%d4,%d5ul,0", 0, A, B, 0xFFFF_FFFF_FFE1_0000, 0),
    ("maddsum.h %e0,%e2,%d4,%d5ul,0", 0, A, B, 0xFFFF_FFFF_FFF5_0000, 0),
    ("msubadm.h %e0,%e2,%d4,%d5ul,0", 0, A, B, 0x000B_0000, 0),
    ("maddms.h %e0,%e2,%d4,%d5ul,1", 0x7FFF_FFFF_FFFF_FFFF, MINUS_ONE, MINUS_ONE, 0x7FFF_FFFF_FFFF_FFFF, V | AV),
    ("maddr.h %d0,%d2,%d4,%d5ul,0", 0x0001_0002, 0x1_0001, 0x7FFF_8000, 0x0001_0002, 0),
    ("maddr.h %d0,%d2,%d4,%d5ul,0", 0x7FFF_0000, 0x0002_0000, 0x7FFF_0000, 0x8000_0000, V | AV),
    ("maddrs.h %d0,%d2,%d4,%d5ul,0", 0x7FFF_0000, 0x0002_0000, 0x7FFF_0000, 0x7FFF_0000, V | AV),
    ("maddr.h %d0,%e2,%d4,%d5ul,0", 0x0000_FFFF_0000_7FFF, 0, 0, 0x0001_0000, 0),
    ("msubr.h %d0,%d2,%d4,%d5ul,0", 0, 0x1_0001, MINUS_ONE, 0x0001_0001, 0),
    ("maddsur.h %d0,%d2,%d4,%d5ul,0", 0, 0x1_0001, MINUS_ONE, 0x0000_0001, 0),
    ("msubadr.h %d0,%d2,%d4,%d5ul,0", 0, 0x1_0001, MINUS_ONE, 0x0001_0000, 0),
];

#[rustfmt::skip]
const FRACTION: &[Case] = &[
    ("mul.q %d0,%d4,%d5,1", 0, 0x4000_0000, 0x4000_0000, 0x2000_0000, 0),
    ("mul.q %d0,%d4,%d5,1", 0, MIN, MIN, 0x8000_0000, V | AV),
    ("mul.q %d0,%d4,%d5,0", 0, MIN, MIN, 0x4000_0000, AV),
    ("mul.q %d0,%d4,%d5,0", 0, 0xFFFF_FFFF, 1, 0xFFFF_FFFF, 0),
    ("mul.q %e0,%d4,%d5,1", 0, MIN, MIN, 0x8000_0000_0000_0000, V | AV),
    ("mul.q %d0,%d4,%d5u,1", 0, MIN, 0x8000_1234, 0x8000_0000, V | AV),
    ("mul.q %d0,%d4,%d5l,1", 0, MIN, 0x1234_8000, 0x8000_0000, V | AV),
    ("mul.q %e0,%d4,%d5u,0", 0, 0xFFFF_FFFF, 0x0002_0000, 0xFFFF_FFFF_FFFF_FFFE, 0),
    ("mul.q %d0,%d4u,%d5u,1", 0, MIN, MIN, 0x7FFF_FFFF, AV),
    ("mulr.q %d0,%d4u,%d5u,1", 0, MIN, MIN, 0x7FFF_0000, AV),
    ("mulr.q %d0,%d4u,%d5u,0", 0, 0x0003_0000, 0x4000_0000, 0x0001_0000, 0),
    ("madd.q %d0,%d2,%d4,%d5,1", 0xFFFF_FFFF, MIN, MIN, 0x7FFF_FFFF, AV),
    ("madds.q %d0,%d2,%d4,%d5,1", 1, MIN, MIN, 0x7FFF_FFFF, V | AV),
    ("madd.q %e0,%e2,%d4u,%d5u,0", 1, 0x1_0000, 0x1_0000, 0x0001_0001, 0),
    // Manual, page 3-246: the shift comes after the subtraction, so 0 - 2^-32 becomes -1 and
    // 0 + 2^-32 becomes 0.
    ("msub.q %d0,%d2,%d4,%d5,0", 0, 1, 1, 0xFFFF_FFFF, 0),
    ("msub.q %d0,%d2,%d4,%d5,0", 0, 0xFFFF_FFFF, 1, 0, 0),
    ("msub.q %d0,%d2,%d4,%d5,1", 5, 0x8000_0000, 1, 6, 0),
    ("msub.q %d0,%d2,%d4,%d5u,0", 5, 1, 0x0001_0000, 4, 0),
    ("msub.q %d0,%d2,%d4,%d5l,0", 5, 1, 0xFFFF, 5, 0),
    ("msub.q %d0,%d2,%d4,%d5l,1", 5, 0x8000, 1, 4, 0),
    ("msub.q %d0,%d2,%d4,%d5,0", 0x8000_0000, 1, 1, 0x7FFF_FFFF, V | AV),
    ("msubs.q %d0,%d2,%d4,%d5,0", 0x8000_0000, 1, 1, 0x8000_0000, V | AV),
    ("msubs.q %e0,%e2,%d4,%d5,1", 0, MIN, MIN, 0x8000_0000_0000_0000, AV),
    ("maddr.q %d0,%d2,%d4u,%d5u,1", 0, MIN, MIN, 0x8000_0000, V | AV),
    ("maddrs.q %d0,%d2,%d4u,%d5u,1", 0, MIN, MIN, 0x7FFF_0000, V | AV),
    ("msubr.q %d0,%d2,%d4l,%d5l,0", 0x0001_8000, 1, 1, 0x0001_0000, 0),
];

#[test]
fn hand_calculated_results() {
    let operations = operations();
    for &(text, accumulator, a, b, expected, flags) in INTEGER.iter().chain(PACKED).chain(FRACTION)
    {
        let (op, operands) = operations.get(text).unwrap_or_else(|| panic!("{text}"));
        let mut regs = registers(accumulator, a, b);
        // Only an extended destination changes D1.
        regs.d[1] = 0xDEAD_BEEF;
        assert_eq!(run(*op, operands, &mut regs), Ok(Flow::Next));
        let result = if text.contains("%e0,") {
            regs.e(0)
        } else {
            assert_eq!(regs.d[1], 0xDEAD_BEEF, "{text}");
            u64::from(regs.d[0])
        };
        assert_eq!(result, expected, "{text} {accumulator:x} {a:x} {b:x}");
        let psw = regs.psw;
        let (v, av) = (flags & V != 0, flags & AV != 0);
        assert_eq!(
            (psw.v(), psw.sv(), psw.av(), psw.sav()),
            (v, v, av, av),
            "{text} {accumulator:x} {a:x} {b:x}"
        );
    }
}

#[test]
fn immediate_and_short_forms() {
    // madd %d12,%d0,%d11,-1
    let (op, operands) = decode(0xC03F_FB13).unwrap();
    let mut regs = registers(0, 0, 0);
    regs.d[0] = 10;
    regs.d[11] = 3;
    run(op, &operands, &mut regs).unwrap();
    assert_eq!(regs.d[12], 7);

    // madd.u %e0,%e4,%d7,511: the constant is zero-extended.
    let (op, operands) = decode(0x045F_F713).unwrap();
    let mut regs = registers(0, 1, 0);
    regs.d[7] = 0x8000_0000;
    run(op, &operands, &mut regs).unwrap();
    assert_eq!(regs.e(0), 0xFF_8000_0001);

    // mul %d3,%d5
    let (op, operands) = decode(0x53E2).unwrap();
    let mut regs = registers(0, 0, 6);
    regs.d[3] = 7;
    run(op, &operands, &mut regs).unwrap();
    assert_eq!(regs.d[3], 42);
}

#[test]
fn overflow_is_sticky_and_carry_is_kept() {
    let (op, operands) = operations()["mul %d0,%d4,%d5"];
    let mut regs = registers(0, 0x1_0000, 0x8000);
    regs.psw.set_c(true);
    run(op, &operands, &mut regs).unwrap();
    regs.d[4] = 1;
    run(op, &operands, &mut regs).unwrap();
    let psw = regs.psw;
    assert!(psw.c() && !psw.v() && psw.sv() && !psw.av() && psw.sav());
}

#[test]
fn destination_may_be_a_factor_and_the_accumulator() {
    // madd %e4,%e4,%d4,%d5: E4 is 3 * 2^32 + 2, plus 2 * 3.
    let (op, operands) = decode(0x446A_5403).unwrap();
    let mut regs = registers(0, 2, 3);
    run(op, &operands, &mut regs).unwrap();
    assert_eq!(regs.e(4), 0x3_0000_0008);
}

#[test]
fn rejected_operations_change_nothing() {
    let odd_destination = 0x126A_5403;
    let odd_accumulator = 0x036A_5403;
    let odd_rounded_accumulator = 0x0378_5443;
    for word in [odd_destination, odd_accumulator, odd_rounded_accumulator] {
        let (op, operands) = decode(word).unwrap();
        let mut regs = registers(1, 2, 3);
        let before = regs.clone();
        assert_eq!(run(op, &operands, &mut regs), Err(Trap::OPD), "{word:08x}");
        assert_eq!(regs, before);
    }
    for text in ["mul.h %e0,%d4,%d5ul,2", "mulms.h %e0,%d4,%d5ul,0"] {
        let (op, operands) = operations()[text];
        let mut regs = registers(1, 2, 3);
        let before = regs.clone();
        let result = run(op, &operands, &mut regs);
        assert!(matches!(result, Err(Trap::Unsupported(_))), "{text}");
        assert_eq!(regs, before);
    }
}
