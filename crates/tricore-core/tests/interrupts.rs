//! Interrupt entry, nesting, WAIT and the handshake with the router.
mod common;
use common::*;
use tricore_base::TrapClass;
use tricore_core::Event;

const LOOP: &[u32] = &[0x0000_001D]; // j 0
/// Counts in D9 of the interrupted program is impossible, since RFE restores it. D0 is global.
const HANDLER: &[u32] = &[
    0x10C2, // add %d0,1
    0x8000, // rfe
];
/// BISR 5 saves the lower context and enables interrupts above priority 5.
const NESTING_HANDLER: &[u32] = &[
    0x05E0,      // bisr 5
    0x0000,      // nop
    0x0240_000D, // rslcx
    0x8000,      // rfe
];
const IE: u32 = 1 << 15;

fn vector(priority: u32) -> u32 {
    BIV + 32 * priority
}

#[test]
fn an_interrupt_needs_ie_and_a_higher_priority() {
    let mut rig = Rig::new(LOOP);
    rig.core.set_pending(7);
    rig.quiet(3);
    assert_eq!(rig.core.take_acknowledged(), None);
    let mut rig = rig.set("ICR", IE | 7);
    assert_eq!(rig.get("ICR"), 7 << 16 | IE | 7);
    rig.quiet(3);
    assert_eq!(rig.core.take_acknowledged(), None);

    let mut rig = rig.set("ICR", IE | 6);
    rig.quiet(1);
    assert_eq!(rig.core.take_acknowledged(), Some(7));
    assert_eq!(rig.core.take_acknowledged(), None);
    assert_eq!(rig.get("PC"), vector(7));
    assert_eq!(rig.get("a11"), CODE);
    assert_eq!(rig.get("ICR"), 7, "IE is off and CCPN is the new priority");
    // PCPN 6, PIE, upper context, and the save area at the head of the list.
    assert_eq!(rig.get("PCXI"), 6 << 22 | 1 << 21 | 1 << 20 | 0x7_0200);
}

#[test]
fn rfe_returns_to_the_interrupted_instruction() {
    let mut rig = Rig::new(LOOP).set("ICR", IE);
    rig.place(vector(3), HANDLER);
    rig.core.set_pending(3);
    rig.quiet(3);
    assert_eq!((rig.get("d0"), rig.get("PC")), (1, CODE));
    assert_eq!(rig.get("ICR"), IE);
    rig.quiet(5);
    assert_eq!(rig.get("d0"), 1, "the acknowledged request is gone");
}

#[test]
fn a_higher_priority_interrupts_a_handler_that_allows_it() {
    let mut rig = Rig::new(LOOP).set("ICR", IE);
    rig.place(vector(5), NESTING_HANDLER);
    rig.place(vector(9), HANDLER);
    let free = rig.get("FCX");
    rig.core.set_pending(5);
    rig.quiet(2); // entry, bisr
    rig.core.set_pending(4);
    rig.quiet(1); // nop: 4 is not above 5
    assert_eq!(rig.get("PC"), vector(5) + 4);
    rig.core.set_pending(9);
    rig.quiet(1);
    assert_eq!(rig.get("PC"), vector(9));
    rig.quiet(2); // add, rfe
    assert_eq!(rig.get("PC"), vector(5) + 4);
    rig.quiet(2); // rslcx, rfe
    assert_eq!(rig.get("PC"), CODE);
    assert_eq!((rig.get("ICR"), rig.get("FCX")), (IE, free));
    assert_eq!(rig.get("d0"), 0, "rslcx restored the lower context");
}

#[test]
fn short_vectors_are_eight_bytes_apart() {
    let mut rig = Rig::new(LOOP).set("ICR", IE).set("BIV", BIV | 1);
    rig.core.set_pending(200);
    rig.quiet(1);
    assert_eq!(rig.get("PC"), BIV + 8 * 200);
}

#[test]
fn wait_ends_with_an_enabled_interrupt() {
    let mut rig = Rig::new(&[0x0580_000D]).set("ICR", IE); // wait
    rig.quiet(1);
    assert!(rig.core.waiting());
    assert_eq!(rig.step().event, Some(Event::Waiting));
    rig.core.set_pending(1);
    assert!(rig.core.attention());
    rig.quiet(1);
    assert!(!rig.core.waiting());
    assert_eq!((rig.get("PC"), rig.get("a11")), (vector(1), CODE + 4));
}

#[test]
fn an_interrupt_without_a_save_area_becomes_a_context_trap() {
    let mut rig = Rig::new(LOOP).set("ICR", IE).set("FCX", 0);
    rig.core.set_pending(1);
    rig.expect_trap(TrapClass::Context, 4, CODE);
    assert_eq!(rig.core.take_acknowledged(), None);
}

#[test]
fn an_nmi_goes_before_an_interrupt() {
    let mut rig = Rig::new(LOOP).set("ICR", IE);
    rig.core.set_pending(255);
    rig.core.raise_nmi();
    rig.expect_trap(TrapClass::Nmi, 0, CODE);
    rig.quiet(1);
    assert_eq!(rig.core.take_acknowledged(), None);
}
