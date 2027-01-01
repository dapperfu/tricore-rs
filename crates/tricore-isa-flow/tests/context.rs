//! Save areas, calls, context traps and the entry to handlers.
mod common;

use common::*;
use proptest::prelude::*;
use tricore_base::{Flow, Regs, TrapClass};
use tricore_isa_flow::context::{enter_interrupt, enter_trap};

/// CALL to itself + 0x100, 32-bit.
const CALL: u32 = 0x0080_006D;
const RET: u32 = 0x9000;
const RFE: u32 = 0x8000;
const SVLCX: u32 = 0x0200_000D;
const RSLCX: u32 = 0x0240_000D;
/// BISR 9, 16-bit.
const BISR: u32 = 0x09E0;

fn first_area(m: &Memory) -> Vec<u32> {
    (0..16).map(|i| m.word(0x7000_0040 + 4 * i)).collect()
}

#[test]
fn call_writes_the_upper_context() {
    let (mut r, mut m) = machine(4);
    r.pcxi = 0x0012_3456;
    step(CALL, &mut r, &mut m).unwrap();
    // PCXI, PSW, A10, A11, D8 to D11, A12 to A15, D12 to D15
    let (a, d) = (|n: u32| 0xA000_0000 + 16 * n, |n: u32| 0xD000_0000 + n);
    let mut expected = vec![0x0012_3456, 0x0000_0B80, a(10), a(11)];
    expected.extend((8..12).map(d));
    expected.extend((12..16).map(a));
    expected.extend((12..16).map(d));
    assert_eq!(first_area(&m), expected);
    assert_eq!((r.pc, r.a[11]), (CODE + 0x100, CODE + 4));
    // PCPN 5, PIE, UL, area 0x70001.
    assert_eq!(r.pcxi, 5 << 22 | 1 << 21 | 1 << 20 | 0x7_0001);
    assert_eq!(r.fcx, 0x7_0002);
    assert_eq!(r.psw.0, 0x0000_0B81);
}

#[test]
fn svlcx_writes_the_lower_context() {
    let (mut r, mut m) = machine(4);
    step(SVLCX, &mut r, &mut m).unwrap();
    // PCXI, A11, A2, A3, D0 to D3, A4 to A7, D4 to D7
    let (a, d) = (|n: u32| 0xA000_0000 + 16 * n, |n: u32| 0xD000_0000 + n);
    let mut expected = vec![0, a(11), a(2), a(3)];
    expected.extend((0..4).map(d));
    expected.extend((4..8).map(a));
    expected.extend((4..8).map(d));
    assert_eq!(first_area(&m), expected);
    assert_eq!(r.pcxi, 5 << 22 | 1 << 21 | 0x7_0001);
}

#[test]
fn nested_calls_return_in_order() {
    let (mut r, mut m) = machine(8);
    let before = r.clone();
    let mut returns = Vec::new();
    for depth in 1..=5 {
        returns.push(r.pc + 4);
        step(CALL, &mut r, &mut m).unwrap();
        assert_eq!(r.psw.cdc(), depth);
        (r.a[12], r.d[8], r.d[0]) = (depth, depth * 2, depth * 3);
    }
    while let Some(pc) = returns.pop() {
        assert_eq!(step(RET, &mut r, &mut m), Ok(Flow::Jump(pc)));
    }
    let mut expected = before;
    // D0 is a lower register, so the calls do not restore it.
    (expected.d[0], expected.pc) = (15, CODE + 4);
    assert_eq!(r, expected);
    // The free list leads through all eight areas again.
    let (mut link, mut count) = (r.fcx, 0);
    while link != 0 {
        link = m.word(0x7000_0000 | (link & 0xFFFF) << 6);
        count += 1;
    }
    assert_eq!(count, 8);
}

#[test]
fn lower_context_round_trip() {
    let (mut r, mut m) = machine(4);
    let before = r.clone();
    step(SVLCX, &mut r, &mut m).unwrap();
    (r.a[2], r.a[11], r.d[7], r.d[8]) = (1, 2, 3, 4);
    step(RSLCX, &mut r, &mut m).unwrap();
    let mut expected = before;
    (expected.d[8], expected.pc) = (4, CODE + 8);
    assert_eq!(r, expected);
}

#[test]
fn a_context_address_has_the_segment_on_top() {
    let (mut r, mut m) = machine(1);
    (r.fcx, r.lcx) = (0x5_FFFE, 0);
    step(SVLCX, &mut r, &mut m).unwrap();
    assert_eq!(m.word(0x503F_FF80 + 4), 0xA000_00B0);
}

/// Runs a word that must trap and leave everything as it was.
fn refused(word: u32, r: &Regs, m: &Memory, tin: u8) {
    let (mut r2, mut m2) = (r.clone(), m.clone());
    assert_eq!(step(word, &mut r2, &mut m2), Err(trap(tin)), "{word:08x}");
    assert_eq!((&r2, &m2), (r, m), "{word:08x}");
}

#[test]
fn an_empty_free_list_is_fcu() {
    let (r, m) = machine(0);
    for word in [CALL, SVLCX, BISR] {
        refused(word, &r, &m, 4);
    }
}

#[test]
fn an_empty_previous_list_is_csu() {
    let (mut r, m) = machine(2);
    r.psw.set_cdc(1);
    for word in [RET, RFE, RSLCX] {
        refused(word, &r, &m, 5);
    }
}

#[test]
fn the_wrong_kind_of_context_is_ctyp() {
    let (mut r, mut m) = machine(4);
    step(CALL, &mut r, &mut m).unwrap();
    refused(RSLCX, &r, &m, 6);
    step(SVLCX, &mut r, &mut m).unwrap();
    refused(RET, &r, &m, 6);
    refused(RFE, &r, &m, 6);
}

#[test]
fn call_depth_limits() {
    // (PSW.CDC, CALL gives CDO, RET gives CDU)
    for (cdc, overflow, underflow) in [
        (0b000_0000, false, true),
        (0b011_1110, false, false),
        (0b011_1111, true, false),
        (0b100_0000, false, true),
        (0b101_1111, true, false),
        (0b111_1100, false, true),
        (0b111_1101, true, false),
        (0b111_1110, true, false),
        (0b111_1111, false, false),
    ] {
        let (mut r, mut m) = machine(4);
        step(CALL, &mut r, &mut m).unwrap();
        r.psw.set_cdc(cdc);
        if overflow {
            refused(CALL, &r, &m, 2);
        } else {
            step(CALL, &mut r.clone(), &mut m.clone()).unwrap();
        }
        if underflow {
            refused(RET, &r, &m, 3);
        } else {
            step(RET, &mut r.clone(), &mut m.clone()).unwrap();
        }
    }
}

#[test]
fn a_call_without_counting_turns_counting_on() {
    let (mut r, mut m) = machine(4);
    r.psw.set_cde(false);
    r.psw.set_cdc(0b011_1111);
    step(CALL, &mut r, &mut m).unwrap();
    assert!(r.psw.cde());
    assert_eq!(r.psw.cdc(), 0b011_1111);
    // The saved PSW has CDE set as well, so counting stays on in the caller.
    assert_eq!(first_area(&m)[1], 0x0000_0BBF);
    step(RET, &mut r, &mut m).unwrap();
    assert_eq!(r.psw.0, 0x0000_0BBF);
}

#[test]
fn a_call_that_fails_keeps_the_count_enable() {
    let (mut r, mut m) = machine(4);
    r.psw.set_cde(false);
    m.writes_left = Some(3);
    let before = r.clone();
    step(CALL, &mut r, &mut m).unwrap_err();
    assert_eq!(r, before);
}

#[test]
fn rfe_in_a_called_function_is_nest() {
    let (mut r, mut m) = machine(4);
    step(CALL, &mut r, &mut m).unwrap();
    refused(RFE, &r, &m, 7);
    r.psw.set_cdc(0);
    step(RFE, &mut r, &mut m).unwrap();
}

#[test]
fn ret_keeps_the_rounding_mode_unless_compatible() {
    for (compat, expected) in [(0, 2), (8, 1)] {
        let (mut r, mut m) = machine(4);
        (r.compat, r.psw.0) = (compat, r.psw.0 | 1 << 24);
        step(CALL, &mut r, &mut m).unwrap();
        r.psw.0 = r.psw.0 & !(3 << 24) | 2 << 24;
        step(RET, &mut r, &mut m).unwrap();
        assert_eq!(r.psw.0 >> 24 & 3, expected);
    }
}

#[test]
fn the_last_area_raises_fcd_after_the_call() {
    let (mut r, mut m) = machine(3);
    r.lcx = 0x7_0001;
    r.btv = BTV | 1;
    // Class 3, and the return address is the first instruction of the callee.
    assert_eq!(step(CALL, &mut r, &mut m), Ok(Flow::Jump(BTV + 0x60)));
    assert_eq!((r.a[11], r.d[15]), (CODE + 0x100, 1));
    assert_eq!(r.syscon & 1, 1);
    // The call is complete: the context of the callee is saved with its return address.
    assert_eq!(m.word(0x7000_0080 + 12), CODE + 4);
    assert_eq!(r.fcx, 0x7_0003);
    step(RFE, &mut r, &mut m).unwrap();
    assert_eq!((r.pc, r.a[11]), (CODE + 0x100, CODE + 4));
    step(RET, &mut r, &mut m).unwrap();
    assert_eq!(r.pc, CODE + 4);
}

#[test]
fn fcd_after_svlcx_and_bisr_returns_to_the_next_instruction() {
    for (word, next) in [(SVLCX, CODE + 4), (BISR, CODE + 2)] {
        let (mut r, mut m) = machine(3);
        r.lcx = 0x7_0001;
        assert_eq!(step(word, &mut r, &mut m), Ok(Flow::Jump(BTV + 0x60)));
        assert_eq!((r.a[11], r.d[15]), (next, 1));
    }
}

#[test]
fn fcd_without_an_area_for_its_handler_is_fcu() {
    let (mut r, mut m) = machine(1);
    step(CALL, &mut r, &mut m).unwrap();
    assert_eq!((r.pc, r.d[15]), (BTV + 0x60, 4));
}

#[test]
fn a_failed_save_keeps_registers_and_free_list() {
    for writes in 0..16 {
        for word in [CALL, SVLCX, BISR] {
            let (mut r, mut m) = machine(3);
            let before = r.clone();
            m.writes_left = Some(writes);
            assert_eq!(step(word, &mut r, &mut m), Err(trap(4)));
            assert_eq!(r, before);
            assert_eq!(m.word(0x7000_0040), 0x7_0002, "after {writes} writes");
        }
    }
}

#[test]
fn bisr_enables_interrupts_at_its_priority() {
    let (mut r, mut m) = machine(3);
    r.icr.set_ie(false);
    step(BISR, &mut r, &mut m).unwrap();
    assert_eq!((r.icr.ie(), r.icr.ccpn()), (true, 9));
    assert_eq!(r.pcxi, 5 << 22 | 0x7_0001);
}

#[test]
fn trap_entry_and_return() {
    let (mut r, mut m) = machine(4);
    // User 1 on the user stack, with PRS 5, S, GW and a call depth of 3.
    r.psw.0 = 0x8000_0000 | 1 << 15 | 1 << 14 | 1 << 12 | 1 << 10 | 1 << 8 | 1 << 7 | 3;
    let before = r.clone();
    enter_trap(TrapClass::SystemCall, 0x21, CODE + 4, &mut r, &mut m).unwrap();
    assert_eq!(r.pc, BTV + 0xC0);
    assert_eq!((r.a[10], r.a[11], r.d[15]), (ISP, CODE + 4, 0x21));
    // Supervisor, interrupt stack, counting on with depth 0. The status bits stay.
    assert_eq!(r.psw.0, 0x8000_0A80);
    assert_eq!((r.icr.ie(), r.icr.ccpn()), (false, 5));
    step(RFE, &mut r, &mut m).unwrap();
    let mut expected = before;
    expected.pc = CODE + 4;
    assert_eq!(r, expected);
}

#[test]
fn a_handler_on_the_interrupt_stack_keeps_the_stack_pointer() {
    let (mut r, mut m) = machine(4);
    enter_interrupt(7, CODE, &mut r, &mut m).unwrap();
    assert_eq!(r.a[10], 0xA000_00A0);
}

#[test]
fn interrupt_entry_and_return() {
    for (vss, vector) in [(0, BIV + 0x12 * 32), (1, BIV + 0x12 * 8)] {
        let (mut r, mut m) = machine(4);
        r.biv |= vss;
        r.psw.set_is(false);
        let before = r.clone();
        enter_interrupt(0x12, CODE, &mut r, &mut m).unwrap();
        assert_eq!(r.pc, vector);
        assert_eq!((r.a[10], r.a[11], r.d[15]), (ISP, CODE, 0xD000_000F));
        assert_eq!((r.icr.ie(), r.icr.ccpn()), (false, 0x12));
        step(RFE, &mut r, &mut m).unwrap();
        assert_eq!(r, before);
    }
}

#[test]
fn the_safe_task_bit_starts_as_syscon_says() {
    // SYSCON.IS is bit 3, for interrupts. SYSCON.TS is bit 4, for traps.
    for (syscon, in_interrupt, in_trap) in [(0, 0, 0), (8, 1, 0), (16, 0, 1)] {
        let (mut r, mut m) = machine(4);
        r.syscon = syscon;
        enter_interrupt(1, CODE, &mut r, &mut m).unwrap();
        assert_eq!(r.psw.0 >> 14 & 1, in_interrupt);
        enter_trap(TrapClass::Bus, 2, CODE, &mut r, &mut m).unwrap();
        assert_eq!(r.psw.0 >> 14 & 1, in_trap);
    }
}

#[test]
fn nested_interrupts_with_bisr() {
    let (mut r, mut m) = machine(8);
    let before = r.clone();
    enter_interrupt(9, CODE, &mut r, &mut m).unwrap();
    step(BISR, &mut r, &mut m).unwrap();
    let inner = r.clone();
    enter_interrupt(20, r.pc, &mut r, &mut m).unwrap();
    step(RFE, &mut r, &mut m).unwrap();
    assert_eq!(r, inner);
    step(RSLCX, &mut r, &mut m).unwrap();
    step(RFE, &mut r, &mut m).unwrap();
    assert_eq!(r, before);
}

#[test]
fn handler_entry_without_a_free_area() {
    let (mut r, mut m) = machine(0);
    let before = r.clone();
    let entry = enter_interrupt(3, CODE, &mut r, &mut m);
    assert_eq!(entry, Err(trap(4)));
    let entry = enter_trap(TrapClass::Bus, 2, CODE, &mut r, &mut m);
    assert_eq!(entry, Err(trap(4)));
    assert_eq!(r, before);
    enter_trap(TrapClass::Context, 4, CODE, &mut r, &mut m).unwrap();
    assert_eq!((r.pc, r.a[11], r.d[15]), (BTV + 0x60, CODE, 4));
    assert_eq!((r.pcxi, r.fcx), (0, 0));
}

#[test]
fn fcd_on_interrupt_entry_returns_to_the_vector() {
    let (mut r, mut m) = machine(3);
    r.lcx = 0x7_0001;
    enter_interrupt(2, CODE, &mut r, &mut m).unwrap();
    assert_eq!((r.pc, r.a[11]), (BTV + 0x60, BIV + 64));
    step(RFE, &mut r, &mut m).unwrap();
    assert_eq!((r.pc, r.a[11], r.icr.ccpn()), (BIV + 64, CODE, 2));
}

proptest! {
    /// Any order of saves and matching restores gives back every register.
    #[test]
    fn saves_and_restores_balance(kinds in prop::collection::vec(0..3u8, 1..20)) {
        let (mut r, mut m) = machine(40);
        let mut stack = Vec::new();
        for kind in kinds {
            stack.push((kind, r.clone()));
            match kind {
                0 => step(CALL, &mut r, &mut m).map(|_| ()).unwrap(),
                1 => step(SVLCX, &mut r, &mut m).map(|_| ()).unwrap(),
                _ => enter_interrupt(11, r.pc, &mut r, &mut m).unwrap(),
            }
        }
        while let Some((kind, mut before)) = stack.pop() {
            step([RET, RSLCX, RFE][usize::from(kind)], &mut r, &mut m).unwrap();
            before.pc = r.pc;
            prop_assert_eq!(&r, &before);
        }
    }
}
