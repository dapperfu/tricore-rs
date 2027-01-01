//! Branch conditions, jumps with a link, fast calls and system instructions.
mod common;

use common::*;
use tricore_base::{Flow, Trap, TrapClass};

/// BRR or BRC: fields at 8 and 12, condition in bit 31, displacement +0x20 bytes.
fn compare(opcode: u32, upper: u32, a: u32, b: u32) -> u32 {
    upper << 31 | 0x10 << 16 | b << 12 | a << 8 | opcode
}

fn taken(word: u32, x: u32, y: u32) -> bool {
    let (mut r, mut m) = machine(0);
    (r.d[1], r.d[2], r.a[1], r.a[2]) = (x, y, x, y);
    match step(word, &mut r, &mut m).unwrap() {
        Flow::Next => false,
        flow => {
            assert_eq!(flow, Flow::Jump(CODE + 0x20));
            true
        }
    }
}

#[test]
fn register_compare() {
    const M1: u32 = u32::MAX;
    // Opcode, bit 31, then the results for (1, 1), (-1, 1) and (1, -1).
    for (opcode, upper, expected) in [
        (0x5F, 0, [true, false, false]), // JEQ
        (0x5F, 1, [false, true, true]),  // JNE
        (0x7F, 0, [true, false, true]),  // JGE
        (0x7F, 1, [true, true, false]),  // JGE.U
        (0x3F, 0, [false, true, false]), // JLT
        (0x3F, 1, [false, false, true]), // JLT.U
        (0x1F, 0, [false, true, true]),  // JNEI
        (0x1F, 1, [false, true, true]),  // JNED
        (0x7D, 0, [true, false, false]), // JEQ.A
        (0x7D, 1, [false, true, true]),  // JNE.A
    ] {
        let word = compare(opcode, upper, 1, 2);
        let got = [(1, 1), (M1, 1), (1, M1)].map(|(x, y)| taken(word, x, y));
        assert_eq!(got, expected, "{word:08x}");
    }
}

#[test]
fn constant_is_signed_or_unsigned_by_operation() {
    // The constant field 15 is -1, or 15 for the unsigned operations.
    assert!(taken(compare(0xDF, 0, 1, 15), u32::MAX, 0));
    assert!(!taken(compare(0xDF, 1, 1, 15), u32::MAX, 0));
    assert!(taken(compare(0xFF, 0, 1, 15), 0, 0));
    assert!(!taken(compare(0xFF, 1, 1, 15), 14, 0));
    assert!(taken(compare(0xFF, 1, 1, 15), 15, 0));
    assert!(!taken(compare(0xBF, 0, 1, 15), 0, 0));
    assert!(taken(compare(0xBF, 1, 1, 15), 14, 0));
}

#[test]
fn jnei_and_jned_count_after_the_compare() {
    for (upper, start, end) in [(0, 7, 8), (1, 0, u32::MAX)] {
        for other in [start, start + 5] {
            let (mut r, mut m) = machine(0);
            (r.d[1], r.d[2]) = (start, other);
            let flow = step(compare(0x1F, upper, 1, 2), &mut r, &mut m).unwrap();
            assert_eq!(flow != Flow::Next, start != other);
            assert_eq!(r.d[1], end);
        }
    }
}

#[test]
fn compare_with_zero_and_bits() {
    // 16-bit, register field 1, displacement field 4 = 8 bytes; results for -1, 0 and 1.
    for (opcode, expected) in [
        (0x76, [false, true, false]), // JZ
        (0xF6, [true, false, true]),  // JNZ
        (0xCE, [false, true, true]),  // JGEZ
        (0x4E, [false, false, true]), // JGTZ
        (0x8E, [true, true, false]),  // JLEZ
        (0x0E, [true, false, false]), // JLTZ
        (0xBC, [false, true, false]), // JZ.A
        (0x7C, [true, false, true]),  // JNZ.A
    ] {
        let got = [u32::MAX, 0, 1].map(|x| {
            let (mut r, mut m) = machine(0);
            (r.d[1], r.a[1]) = (x, x);
            step(0x1400 | opcode, &mut r, &mut m).unwrap() == Flow::Jump(CODE + 8)
        });
        assert_eq!(got, expected, "{opcode:02x}");
    }
    // JZ.T and JNZ.T on bit 17 of D1.
    for (upper, clear, set) in [(0, true, false), (1, false, true)] {
        let word = compare(0xEF, upper, 1, 1);
        assert_eq!(taken(word, !(1 << 17), 0), clear);
        assert_eq!(taken(word, 1 << 17, 0), set);
    }
}

#[test]
fn loop_counts_and_jumps_back() {
    let (mut r, mut m) = machine(0);
    r.a[3] = 2;
    // LOOP A3 with displacement field 14: 2 halfwords back.
    let word = 0x3EFC;
    assert_eq!(step(word, &mut r, &mut m), Ok(Flow::Jump(CODE - 4)));
    assert_eq!(step(word, &mut r, &mut m), Ok(Flow::Jump(CODE - 8)));
    assert_eq!(step(word, &mut r, &mut m), Ok(Flow::Next));
    assert_eq!(r.a[3], u32::MAX);
}

#[test]
fn loop_on_a_global_register_needs_gw() {
    for register in 0..16 {
        // 16-bit and 32-bit LOOP, both 4 bytes back.
        for word in [0x0EFC | register << 12, 0x7FFE_00FD | register << 12] {
            let (mut r, mut m) = machine(0);
            r.psw.set_gw(false);
            let before = r.clone();
            if [0, 1, 8, 9].contains(&register) {
                assert_eq!(step(word, &mut r, &mut m), Err(Trap::GRWP));
                assert_eq!(r, before);
                r.psw.set_gw(true);
            }
            let jump = Ok(Flow::Jump(CODE - 4));
            assert_eq!(step(word, &mut r, &mut m), jump, "{word:08x}");
        }
    }
}

#[test]
fn jumps_with_a_link() {
    // JL -2, JLA 0xA0000100 and JLI A11, which reads its target before it writes A11.
    for (word, target) in [
        (0xFFFF_FF5D, CODE - 2),
        (0x0080_A0DD, 0xA000_0100),
        (0x0020_0B2D, 0xA000_00B0),
    ] {
        let (mut r, mut m) = machine(0);
        r.a[11] |= 1;
        assert_eq!(step(word, &mut r, &mut m), Ok(Flow::Jump(target)));
        assert_eq!(r.a[11], CODE + 4);
    }
}

#[test]
fn fast_call_uses_only_the_stack() {
    let (mut r, mut m) = machine(0);
    let before = r.clone();
    // FCALLI A3
    let flow = step(0x0010_032D, &mut r, &mut m);
    assert_eq!(flow, Ok(Flow::Jump(0xA000_0030)));
    assert_eq!((r.a[10], r.a[11]), (0xA000_009C, CODE + 4));
    assert_eq!(m.word(0xA000_009C), 0xA000_00B0);
    step(0x7000, &mut r, &mut m).unwrap();
    let mut expected = before;
    expected.pc = CODE + 4;
    assert_eq!(r, expected);
}

#[test]
fn a_failed_fast_call_changes_nothing() {
    let (mut r, mut m) = machine(0);
    r.a[10] = 0x7000_0002;
    let before = r.clone();
    for word in [0x0010_032D, 0x7000] {
        assert_eq!(step(word, &mut r, &mut m), Err(Trap::ALN));
        assert_eq!(r, before);
    }
}

#[test]
fn interrupt_control_and_privilege() {
    const ENABLE: u32 = 0x0300_000D;
    const DISABLE: u32 = 0x0340_000D;
    const DISABLE_D3: u32 = 0x03C0_030D;
    const RESTORE_D3: u32 = 0x0380_030D;
    let (mut r, mut m) = machine(0);
    step(DISABLE_D3, &mut r, &mut m).unwrap();
    assert_eq!((r.d[3], r.icr.ie()), (1, false));
    step(RESTORE_D3, &mut r, &mut m).unwrap();
    assert!(r.icr.ie());
    step(DISABLE, &mut r, &mut m).unwrap();
    assert!(!r.icr.ie());
    step(ENABLE, &mut r, &mut m).unwrap();
    assert!(r.icr.ie());

    const U1_IED: u32 = 1 << 16;
    // PSW.IO, SYSCON, and whether the instructions are allowed.
    for (io, syscon, allowed) in [
        (0, 0, false),
        (1, 0, true),
        (1, U1_IED, false),
        (2, U1_IED, true),
    ] {
        r.psw.set_io(io);
        r.syscon = syscon;
        let expected = if allowed {
            Ok(Flow::Next)
        } else {
            Err(Trap::PRIV)
        };
        for word in [ENABLE, DISABLE, DISABLE_D3, RESTORE_D3] {
            assert_eq!(step(word, &mut r, &mut m), expected, "{word:08x} IO {io}");
        }
    }
}

#[test]
fn supervisor_instructions() {
    // MTCR PSW, BISR and RFM
    for word in [0x0FE0_43CD, 0x09E0, 0x0140_000D] {
        for io in [0, 1] {
            let (mut r, mut m) = machine(2);
            r.psw.set_io(io);
            let before = (r.clone(), m.clone());
            assert_eq!(step(word, &mut r, &mut m), Err(Trap::PRIV));
            assert_eq!((r, m), before);
        }
    }
}

#[test]
fn special_registers() {
    let (mut r, mut m) = machine(0);
    step(0x0FE0_43CD, &mut r, &mut m).unwrap();
    assert_eq!(m.csfr[&0xFE04], 0xD000_0003);
    r.psw.set_io(0);
    step(0x5FE0_404D, &mut r, &mut m).unwrap();
    assert_eq!(r.d[5], 0xD000_0003);
}

#[test]
fn software_traps() {
    let (mut r, mut m) = machine(0);
    // SYSCALL 0x107: the trap number has eight bits.
    let syscall = step(0x0090_70AD, &mut r, &mut m);
    assert_eq!(syscall, Err(Trap::after(TrapClass::SystemCall, 7)));
    let (trapv, trapsv) = (0x0500_000D, 0x0540_000D);
    assert_eq!(step(trapv, &mut r, &mut m), Ok(Flow::Next));
    assert_eq!(step(trapsv, &mut r, &mut m), Ok(Flow::Next));
    r.psw.set_overflow(true, true);
    let assertion = |tin| Err(Trap::new(TrapClass::Assertion, tin));
    assert_eq!(step(trapv, &mut r, &mut m), assertion(1));
    assert_eq!(step(trapsv, &mut r, &mut m), assertion(2));
    // RSTV clears V, SV, AV and SAV, and keeps the carry.
    r.psw.set_c(true);
    step(0x2F, &mut r, &mut m).unwrap();
    assert_eq!(r.psw.0, 0x8000_0B80);
}

#[test]
fn debug_wait_and_barriers() {
    let (mut r, mut m) = machine(0);
    assert_eq!(step(0xA000, &mut r, &mut m), Ok(Flow::Next));
    m.csfr.insert(0xFD00, 1);
    assert_eq!(step(0xA000, &mut r, &mut m), Ok(Flow::Debug));
    assert_eq!(step(0x0580_000D, &mut r, &mut m), Ok(Flow::Wait));
    for word in [0, 0x0D, 0x0480_000D, 0x04C0_000D] {
        assert_eq!(step(word, &mut r, &mut m), Ok(Flow::Next));
    }
}

#[test]
fn return_from_the_debug_monitor() {
    const RFM: u32 = 0x0140_000D;
    let (mut r, mut m) = machine(0);
    // Only DBGSR.DE decides, not an active debug trap.
    m.csfr.extend([(0xFD48, 1), (0xFD44, 0x7000_1000)]);
    let before = r.a;
    assert_eq!(step(RFM, &mut r, &mut m), Ok(Flow::Next));
    assert_eq!((r.a, m.csfr[&0xFD48]), (before, 1));
    m.csfr.insert(0xFD00, 1);
    m.words.extend([
        (0x7000_1000, 0x11),
        (0x7000_1004, 0x0B80),
        (0x7000_1008, 0x22),
        (0x7000_100C, 0x33),
    ]);
    // PCPN 3, and PIE clear.
    r.pcxi = 3 << 22;
    let flow = step(RFM, &mut r, &mut m);
    assert_eq!(flow, Ok(Flow::Jump(0xA000_00B0)));
    assert_eq!((r.pcxi, r.a[10], r.a[11]), (0x11, 0x22, 0x33));
    assert_eq!((r.icr.ie(), r.icr.ccpn()), (false, 3));
    assert_eq!(m.csfr[&0xFD48], 0);
}
