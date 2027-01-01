//! Small programs. The words come from the assembler with -mtc162.
mod common;
use common::*;
use tricore_core::{Core, CoreConfig, Event};

const SUM: &[u32] = &[
    0x0082,      // mov %d0,0
    0x1000_A03B, // mov %d1,10
    0x92A0,      // mov.a %a2,9
    0x1042,      // add %d0,%d1
    0xF1C2,      // add %d1,-1
    0x7FFE_20FD, // loop %a2,8
    0xA000,      // debug
];

#[test]
fn a_loop_sums_ten_numbers() {
    let mut rig = Rig::new(SUM);
    rig.core.set_debug_enabled(true);
    assert_eq!(rig.run(), Event::Debug);
    assert_eq!(rig.get("d0"), 55);
    assert_eq!(rig.get("PC"), CODE + 18);
}

#[test]
fn the_debug_instruction_does_nothing_without_a_debugger() {
    let mut rig = Rig::new(&[0xA000, 0x7282]); // debug; mov %d2,7
    rig.quiet(2);
    assert_eq!(rig.get("d2"), 7);
}

#[test]
fn a_call_saves_the_upper_context_and_ret_restores_it() {
    let mut rig = Rig::new(&[
        0x0004_006D, // call 8
        0x7282,      // mov %d2,7
        0xA000,      // debug
        0x5882,      // mov %d8,5
        0x3FE1_C04D, // mfcr %d3,$core_id
        0x9000,      // ret
    ])
    .set("d8", 0x1234);
    let free = rig.get("FCX");
    rig.core.set_debug_enabled(true);
    rig.quiet(2);
    assert_eq!(rig.get("d8"), 5);
    assert_eq!(rig.get("a11"), CODE + 4);
    assert_eq!(rig.get("FCX"), free + 1);
    assert_eq!(rig.run(), Event::Debug);
    assert_eq!(
        (rig.get("d8"), rig.get("d3"), rig.get("d2")),
        (0x1234, 0, 7)
    );
    assert_eq!(rig.get("FCX"), free);
}

/// The program replaces `mov %d2,1` by `mov %d2,2` after it ran once.
const PATCH: &[u32] = &[
    0x2482,      // mov %d4,2
    0x1282,      // mov %d2,1
    0x21B4,      // st.h [%a2],%d1
    0xFFFE_149F, // jned %d4,1,2
    0xA000,      // debug
];

#[test]
fn a_store_to_code_takes_effect_through_either_address() {
    for view in [CODE, PSPR] {
        let mut rig = Rig::new(PATCH).set("a2", view + 2).set("d1", 0x2282);
        rig.core.set_debug_enabled(true);
        assert_eq!(rig.run(), Event::Debug);
        assert_eq!(rig.get("d2"), 2);
    }
}

#[test]
fn a_store_to_the_second_half_of_an_instruction_takes_effect() {
    // mov %d1,10; then the same instruction again after a patch to mov %d1,26.
    let mut rig = Rig::new(&[0x1000_A03B]);
    rig.quiet(1);
    assert_eq!(rig.get("d1"), 10);
    rig.place(CODE + 0x100, &[0x21B4]); // st.h [%a2],%d1
    let mut rig = rig
        .set("a2", CODE + 2)
        .set("d1", 0x1001)
        .set("PC", CODE + 0x100);
    rig.quiet(1);
    let mut rig = rig.set("PC", CODE);
    rig.quiet(1);
    assert_eq!(rig.get("d1"), 0x1A);
}

#[test]
fn decoded_code_needs_no_bus_until_another_master_changes_it() {
    let mut rig = Rig::new(&[0x1282]); // mov %d2,1
    rig.quiet(1);
    assert_eq!(rig.bus.fetches, 1);
    let mut rig = rig.set("PC", CODE);
    rig.quiet(1);
    assert_eq!(rig.bus.fetches, 1);
    rig.place(CODE, &[0x2282]); // mov %d2,2
    rig.core.code_written(PSPR, 2);
    let mut rig = rig.set("PC", CODE);
    rig.quiet(1);
    assert_eq!((rig.get("d2"), rig.bus.fetches), (2, 2));
}

#[test]
fn cached_and_uncached_flash_share_decoded_code() {
    let mut rig = Rig::new(&[]);
    rig.bus.flash.load(FLASH, &bytes(&[0x1282])).unwrap();
    for start in [0x8000_0000, FLASH] {
        rig = rig.set("PC", start);
        rig.quiet(1);
        assert_eq!(rig.get("PC"), start + 2);
    }
    assert_eq!(rig.bus.fetches, 1);
}

#[test]
fn a_saved_cpu_continues_in_the_same_way() {
    let mut rig = Rig::new(SUM);
    rig.quiet(9);
    let mut copy = Core::new(CoreConfig::default());
    copy.load(&rig.core.save().unwrap()).unwrap();
    assert_eq!(copy.regs(), rig.core.regs());
    rig.quiet(20);
    for _ in 0..20 {
        assert_eq!(copy.step(&mut rig.bus).event, None);
    }
    assert_eq!(copy.regs(), rig.core.regs());

    let mut other = Core::new(CoreConfig {
        core_id: 1,
        ..CoreConfig::default()
    });
    assert!(other.load(&rig.core.save().unwrap()).is_err());
}

#[test]
fn a_step_works_through_a_bus_object() {
    let mut rig = Rig::new(SUM);
    let bus: &mut dyn tricore_memory::Bus = &mut rig.bus;
    assert_eq!(rig.core.step(bus).cycles, 1);
}
