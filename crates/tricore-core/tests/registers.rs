//! Core registers through MFCR and MTCR, through the bus view, and by name.
mod common;
use common::*;
use tricore_core::{Core, CoreConfig, Event, offset_of, registers};
use tricore_memory::BusErrorKind;

const MFCR_D1: u32 = 0x1000_004D;
const MTCR_D0: u32 = 0x0000_00CD;

/// The offset field is bits 27:12.
fn mfcr(name: &str) -> u32 {
    MFCR_D1 | u32::from(offset_of(name).unwrap()) << 12
}
fn mtcr(name: &str) -> u32 {
    MTCR_D0 | u32::from(offset_of(name).unwrap()) << 12
}
fn read(name: &str) -> Result<u32, String> {
    let mut rig = Rig::new(&[mfcr(name)]);
    match rig.step().event {
        None => Ok(rig.get("d1")),
        Some(Event::Unsupported(what)) => Err(what),
        other => panic!("{other:?}"),
    }
}

/// Words that the assembler gives for these instructions.
#[test]
fn the_helpers_encode_as_the_assembler_does() {
    assert_eq!(mfcr("PSW"), 0x1FE0_404D);
    assert_eq!(mfcr("DSTR"), 0x1901_004D);
    assert_eq!(mtcr("BTV"), 0x0FE2_40CD);
    assert_eq!(mtcr("CCTRL"), 0x0FC0_00CD);
}

#[test]
fn names_and_offsets_follow_the_header() {
    for (name, offset) in [
        ("SEGEN", 0x1030),
        ("TASK_ASI", 0x8004),
        ("DPR17_U", 0xC08C),
        ("CPR9_L", 0xD048),
        ("CPXE_5", 0xE044),
        ("DPRE_3", 0xE01C),
        ("DPWE_4", 0xE060),
        ("TPS_TIMER2", 0xE40C),
        ("TR7_ADR", 0xF03C),
        ("M3CNT", 0xFC14),
        ("fcx", 0xFE38),
    ] {
        assert_eq!(offset_of(name), Some(offset), "{name}");
    }
    assert_eq!(offset_of("DPR18_L"), None);
    // The header has this number of core registers, without the general registers.
    assert_eq!(registers().count(), 154);
}

#[test]
fn identification_and_sizes_come_from_the_device() {
    assert_eq!(read("DCON2"), Ok(240 << 16 | 16));
    assert_eq!(read("PCON2"), Ok(64 << 16 | 32));
    assert_eq!(read("CORE_ID"), Ok(0));
    assert!(read("CPU_ID").unwrap_err().contains("CPU_ID"));
    let core = Core::new(CoreConfig {
        core_id: 6,
        cpu_id: Some(0x1234),
        ..CoreConfig::default()
    });
    assert_eq!(core.read_register("CORE_ID"), Some(6));
    assert_eq!(core.read_register("CPU_ID"), Some(0x1234));
}

#[test]
fn unknown_values_are_reported() {
    assert!(read("DCX").unwrap_err().contains("DCX"));
    let mut rig = Rig::new(&[0x19FF_C04D]); // mfcr %d1,0x9ffc
    assert!(matches!(rig.step().event, Some(Event::Unsupported(what)) if what.contains("9FFC")));
}

/// Volume 2 of the architecture manual, figure 19 and page 3-274.
#[test]
fn mtcr_without_a_register_has_no_effect() {
    // mtcr with %d0: no register, D1, A0, and a part of PSW
    for offset in [0x9FFCu32, 0xFF04, 0xFF80, 0xFE05] {
        let mut rig = Rig::new(&[0xCD | offset << 12]).set("d0", u32::MAX);
        let registers = ["d1", "a0", "psw"];
        let before = registers.map(|name| rig.get(name));
        rig.quiet(1);
        assert_eq!(registers.map(|name| rig.get(name)), before, "{offset:x}");
    }
}

#[test]
fn mtcr_changes_only_writable_bits() {
    for (name, kept) in [
        ("PSW", 0xFF00_FFFFu32),
        ("FCX", 0xF_FFFF),
        ("PCXI", 0x3FFF_FFFF),
        ("DPR5_L", 0xFFFF_FFF8),
        ("CPR5_U", 0xFFFF_FFE0),
        ("CPXE_4", 0x3FF),
        ("DPRE_0", 0x3_FFFF),
        ("CORE_ID", 0),
    ] {
        let mut rig = Rig::new(&[mtcr(name)]).set("d0", u32::MAX);
        rig.quiet(1);
        assert_eq!(rig.get(name), kept, "{name}");
    }
    let mut rig = Rig::new(&[mtcr("ICR")]).set("d0", 0xFF_00FF);
    rig.core.set_pending(3);
    rig.quiet(1);
    assert_eq!(rig.get("ICR"), 3 << 16 | 0xFF, "PIPN belongs to the router");
}

#[test]
fn endinit_guards_the_vector_tables() {
    let program = [mtcr("BTV")];
    let mut rig = Rig::new(&program).set("d0", 0x8000_0101);
    let Some(Event::Unsupported(what)) = rig.step().event else {
        panic!("the write was accepted");
    };
    assert!(what.contains("BTV") && what.contains("ENDINIT"), "{what}");
    assert_eq!(rig.get("BTV"), BTV);
    let offset = offset_of("BTV").unwrap();
    assert_eq!(rig.core.write_csfr(offset, 0), Err(BusErrorKind::Denied));
    rig.core.set_endinit_open(true);
    rig.quiet(1);
    assert_eq!(rig.get("BTV"), 0x8000_0100);
}

#[test]
fn compat_decides_whether_syscon_is_protected() {
    let mut rig = Rig::new(&[mtcr("SYSCON")]).set("d0", 2);
    rig.quiet(1);
    assert_eq!(rig.get("SYSCON"), 2);
    rig.core.set_safety_endinit_open(true);
    rig.core
        .write_csfr(offset_of("COMPAT").unwrap(), 1 << 3)
        .unwrap();
    rig.core.set_safety_endinit_open(false);
    let syscon = offset_of("SYSCON").unwrap();
    assert_eq!(rig.core.write_csfr(syscon, 0), Err(BusErrorKind::Denied));
    assert_eq!(rig.core.write_csfr(syscon, 2), Ok(()));
}

#[test]
fn counters_count_nominal_cycles_and_keep_an_overflow() {
    let mut rig = Rig::new(&[mtcr("CCTRL"), 0, 0, 0, mfcr("CCNT")]).set("d0", 2);
    rig.quiet(5);
    // The writing instruction itself and three NOPs.
    assert_eq!(rig.get("d1"), 4);
    assert_eq!(rig.get("ICNT"), 5);
    let mut rig = rig.set("CCNT", 0x7FFF_FFFF).set("PC", CODE + 4);
    rig.quiet(2);
    assert_eq!(rig.get("CCNT"), 0x8000_0001);
    rig.core.idle(100);
    assert_eq!((rig.get("CCNT"), rig.get("ICNT")), (0x8000_0065, 7));
}

/// The sequence of iLLD IfxCpu_startCore.
#[test]
fn another_cpu_starts_a_cpu_in_boot_halt() {
    let mut rig = Rig::new(&[0]);
    rig.core = Core::new(CoreConfig {
        boot_halt: true,
        ..CoreConfig::default()
    });
    let step = rig.step();
    assert_eq!((step.cycles, step.event), (0, Some(Event::Halted)));
    let (pc, syscon) = (offset_of("PC").unwrap(), offset_of("SYSCON").unwrap());
    assert_eq!(rig.core.read_csfr(offset_of("DBGSR").unwrap()), Ok(2));
    rig.core.write_csfr(pc, CODE).unwrap();
    let value = rig.core.read_csfr(syscon).unwrap();
    assert_eq!(value, 1 << 24);
    rig.core.write_csfr(syscon, value & !(1 << 24)).unwrap();
    rig.quiet(1);
    assert_eq!(rig.get("PC"), CODE + 2);
    assert!(rig.core.write_csfr(pc, CODE).is_err(), "it runs now");
}

#[test]
fn a_debugger_halts_and_resumes() {
    let mut rig = Rig::new(&[0, 0]);
    rig.core.halt();
    assert_eq!(rig.run(), Event::Halted);
    rig.core.resume();
    rig.quiet(1);
}

#[test]
fn the_bus_view_has_the_general_registers() {
    let mut rig = Rig::new(&[]).set("d7", 77).set("a15", 15);
    assert_eq!(rig.core.read_csfr(0xFF1C), Ok(77));
    assert_eq!(rig.core.read_csfr(0xFFBC), Ok(15));
    rig.core.write_csfr(0xFF80, 9).unwrap();
    assert_eq!(rig.get("a0"), 9);
    assert!(rig.core.read_csfr(0xFF40).is_err());
}

#[test]
fn names_of_general_registers() {
    let rig = Rig::new(&[]).set("SP", 1).set("D15", 2);
    assert_eq!((rig.get("a10"), rig.get("d15")), (1, 2));
    assert_eq!(rig.core.read_register("d16"), None);
    assert_eq!(rig.core.read_register(""), None);
    assert_eq!(rig.core.read_register("é"), None);
}

#[test]
fn module_registers_accept_only_inactive_functions() {
    let mut core = Core::new(CoreConfig::default());
    assert_eq!(core.read_sfr(0x1100), Ok(0x3F3F_3F3F));
    core.write_sfr(0x1100, 0x2221_2120).unwrap();
    assert_eq!(core.read_sfr(0x1100), Ok(0x2221_2120));
    core.write_sfr(0xE000, 0x7000_001F).unwrap();
    assert_eq!(core.read_sfr(0xE000), Ok(0x7000_0000));
    assert_eq!(core.write_sfr(0xE008, u32::MAX), Ok(()));
    for (offset, data) in [(0xE008, 1), (0xFB00, 1), (0xFB10, 1 << 31), (0xD000, 1)] {
        let result = core.write_sfr(offset, data);
        assert!(
            matches!(result, Err(BusErrorKind::Unsupported { .. })),
            "{offset:X}"
        );
    }
    assert_eq!(core.read_sfr(0x2000), Err(BusErrorKind::Denied));
}

#[test]
fn a_program_reaches_the_registers_of_its_own_cpu() {
    // st.w [%a2],%d1 ; ld.w %d2,[%a2]
    let mut rig = Rig::new(&[0x2174, 0x2254])
        .set("A2", 0xF880_1100)
        .set("D1", 0x2221_2120);
    rig.quiet(2);
    assert_eq!(rig.get("d2"), 0x2221_2120);
    assert_eq!(rig.core.read_sfr(0x1100), Ok(0x2221_2120));
}

#[test]
fn a_repeated_instruction_counts() {
    let mut rig = Rig::new(&[0x003C]).set("CCTRL", 2); // j . ; CE
    rig.quiet(1);
    let (cycles, instructions) = (rig.get("CCNT"), rig.get("ICNT"));
    assert!(rig.core.repeat(1000));
    assert_eq!(rig.get("CCNT"), cycles + 1000);
    assert_eq!(rig.get("ICNT"), instructions + 1000);
}
