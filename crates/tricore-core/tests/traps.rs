//! Every trap class with the recorded error state. Class 0 has no source, because TC3xx has no
//! MMU.
mod common;
use common::*;
use tricore_base::TrapClass;
use tricore_core::Event;

const LD_W: u32 = 0x2154; // ld.w %d1,[%a2]
const ST_W: u32 = 0x2174; // st.w [%a2],%d1
const ST_H: u32 = 0x21B4; // st.h [%a2],%d1
const LD_D: u32 = 0x0940_2209; // ld.d %e2,[%a2]
const LDMST: u32 = 0x0840_2249; // ldmst [%a2]0,%e2
const MTCR_PSW: u32 = 0x0FE0_40CD; // mtcr $psw,%d0
const CALL_8: u32 = 0x0004_006D; // call 8
const RET: u32 = 0x9000;
const TRAPV: u32 = 0x0500_000D;
const SYSCALL_5: u32 = 0x0080_50AD;
const DIV_F: u32 = 0x2051_434B; // div.f %d2,%d3,%d4
const MOV_A0: u32 = 0x10A0; // mov.a %a0,1

const PSW_SUPERVISOR: u32 = 0xB80;
const PSW_USER_0: u32 = 0x380;
const PSW_USER_1: u32 = 0x780;
const PROTEN: u32 = 1 << 1;
const DSTR_SRE: u32 = 1;
const DSTR_GAE: u32 = 1 << 1;
const DSTR_LBE: u32 = 1 << 2;
const DSTR_SCE: u32 = 1 << 17;
const DSTR_CAC: u32 = 1 << 18;
const DSTR_MPE: u32 = 1 << 19;
const DSTR_CLE: u32 = 1 << 20;
const DSTR_ALN: u32 = 1 << 24;

/// One data access that traps at once, and the state that it leaves.
fn data_trap(insn: u32, addr: u32, class: TrapClass, tin: u8, dstr: u32) {
    let mut rig = Rig::new(&[insn]).set("a2", addr);
    rig.expect_trap(class, tin, CODE);
    assert_eq!(rig.get("DSTR"), dstr, "0x{addr:08X}");
    if dstr != 0 {
        assert_eq!(rig.get("DEADD"), addr);
    }
}

#[test]
fn privileged_instructions_trap_for_users() {
    for psw in [PSW_USER_0, PSW_USER_1] {
        let mut rig = Rig::new(&[MTCR_PSW]).set("PSW", psw);
        rig.expect_trap(TrapClass::Protection, 1, CODE);
        // Supervisor, interrupt stack, call depth 0, no write to the global registers.
        assert_eq!(rig.get("PSW"), 0xA80);
    }
}

#[test]
fn peripheral_space_is_closed_to_user_0_and_shows_the_privilege_of_others() {
    let access = |psw, syscon| {
        let mut rig = Rig::new(&[LD_W]).set("PSW", psw).set("SYSCON", syscon);
        rig = rig.set("a2", REGISTER);
        let event = rig.step().event;
        (event, rig.bus.seen.map(|a| a.supervisor))
    };
    let denied = Event::Trapped {
        class: TrapClass::Protection,
        tin: 5,
    };
    assert_eq!(access(PSW_USER_0, 0), (Some(denied), None));
    assert_eq!(access(PSW_USER_1, 0), (None, Some(false)));
    assert_eq!(access(PSW_USER_1, 1 << 17), (None, Some(true)));
    assert_eq!(access(PSW_SUPERVISOR, 0), (None, Some(true)));
}

#[test]
fn address_zero_and_global_registers_are_guarded() {
    data_trap(LD_W, 0, TrapClass::Protection, 6, 0);
    let mut rig = Rig::new(&[MOV_A0]).set("PSW", 0xA80); // PSW.GW is 0
    rig.expect_trap(TrapClass::Protection, 7, CODE);
}

/// Set 2 may read two ranges, write the first and execute one block.
fn protected(program: &[u32], addr: u32) -> Rig {
    Rig::new(program)
        .set("DPR3_L", 0xD000_0100)
        .set("DPR3_U", 0xD000_0108)
        .set("DPR17_L", 0xD000_0108)
        .set("DPR17_U", 0xD000_0110)
        .set("CPR9_L", CODE)
        .set("CPR9_U", CODE + 32)
        .set("DPRE_2", 1 << 3 | 1 << 17)
        .set("DPWE_2", 1 << 3)
        .set("CPXE_2", 1 << 9)
        .set("PSW", PSW_SUPERVISOR | 2 << 12)
        .set("SYSCON", PROTEN)
        .set("a2", addr)
}

#[test]
fn protection_ranges_limit_reads_and_writes() {
    let outcome = |insn, addr| {
        let mut rig = protected(&[insn], addr);
        match rig.step().event {
            None => None,
            Some(Event::Trapped { class, tin }) => {
                assert_eq!(class, TrapClass::Protection);
                assert_eq!((rig.get("DSTR"), rig.get("DEADD")), (DSTR_MPE, addr));
                Some(tin)
            }
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(outcome(LD_W, 0xD000_00FC), Some(2));
    assert_eq!(outcome(LD_W, 0xD000_0100), None);
    assert_eq!(outcome(LD_W, 0xD000_0106), None, "both ranges allow it");
    assert_eq!(outcome(LD_W, 0xD000_010C), None);
    assert_eq!(outcome(LD_W, 0xD000_010E), Some(2));
    assert_eq!(outcome(LD_W, 0xD000_0110), Some(2));
    assert_eq!(outcome(ST_W, 0xD000_0104), None);
    assert_eq!(outcome(ST_W, 0xD000_0106), Some(3));
    assert_eq!(outcome(ST_W, 0xD000_0108), Some(3));
}

#[test]
fn protection_ranges_limit_execution() {
    let mut rig = protected(&[0; 32], 0);
    rig.quiet(16);
    rig.expect_trap(TrapClass::Protection, 4, CODE + 32);
    assert_eq!(rig.get("PSW") >> 12 & 3, 0, "the handler uses set 0");
    // A 32-bit instruction whose second half is outside, before and after it is decoded.
    let mut program = vec![0; 15];
    program.push(0x1000_A03B); // mov %d1,10
    let mut rig = protected(&program, 0);
    for _ in 0..2 {
        rig = rig
            .set("PC", CODE + 30)
            .set("PSW", PSW_SUPERVISOR | 2 << 12);
        rig.expect_trap(TrapClass::Protection, 4, CODE + 30);
        rig = rig.set("PC", CODE + 30).set("SYSCON", 0);
        rig.quiet(1);
        rig = rig.set("SYSCON", PROTEN);
    }
}

#[test]
fn the_enable_bit_turns_protection_on() {
    let mut rig = protected(&[LD_W], 0xD000_0200).set("SYSCON", 0);
    rig.quiet(1);
}

#[test]
fn illegal_opcodes_and_odd_pairs_trap() {
    let mut rig = Rig::new(&[0xFF00_00C3]); // objdump knows no instruction for it
    rig.expect_trap(TrapClass::Instruction, 1, CODE);
    let mut rig = Rig::new(&[LD_D | 1 << 8]).set("a2", 0xD000_0000); // ld.d into D3/D4
    rig.expect_trap(TrapClass::Instruction, 3, CODE);
}

#[test]
fn alignment_rules() {
    let class = TrapClass::Instruction;
    data_trap(LD_W, 0xD000_0001, class, 4, DSTR_ALN);
    data_trap(ST_H, 0xD000_0003, class, 4, DSTR_ALN);
    data_trap(LDMST, 0xD000_0002, class, 4, DSTR_ALN);
    data_trap(LD_W, REGISTER + 2, class, 4, DSTR_ALN);
    let mut rig = Rig::new(&[LD_W]).set("a2", 0xD000_0002);
    rig.bus.dspr.load(DSPR + 2, &[1, 2, 3, 4]).unwrap();
    rig.quiet(1);
    assert_eq!(rig.get("d1"), 0x0403_0201);
}

#[test]
fn invalid_addresses_trap() {
    let class = TrapClass::Instruction;
    data_trap(LD_W, 0xCFFF_FFFE, class, 5, DSTR_SCE);
    data_trap(LD_W, 0xF881_FE1C, class, 5, DSTR_CAC);
}

#[test]
fn local_views_end_with_the_memory() {
    let class = TrapClass::Bus;
    data_trap(LD_W, 0xD003_C000, class, 2, DSTR_SRE);
    data_trap(LD_W, 0xD003_BFFE, class, 2, DSTR_SRE);
    data_trap(ST_W, 0xC001_0000, class, 2, DSTR_GAE);
    let mut rig = Rig::new(&[LD_W]).set("a2", 0xD003_BFFC);
    rig.quiet(1);
}

#[test]
fn a_failed_load_is_synchronous() {
    data_trap(LD_W, DENIED, TrapClass::Bus, 2, DSTR_LBE);
    data_trap(LD_W, 0x3000_0000, TrapClass::Bus, 2, DSTR_LBE);
}

#[test]
fn a_failed_store_is_asynchronous_and_keeps_the_first_address() {
    let mut rig = Rig::new(&[ST_W, 0]).set("a2", DENIED);
    rig.quiet(1);
    rig.expect_trap(TrapClass::Bus, 3, CODE + 2);
    assert_eq!((rig.get("DATR"), rig.get("DEADD")), (1 << 3, DENIED));
    rig = rig.set("PC", CODE).set("a2", 0x3000_0000);
    rig.quiet(1);
    rig.expect_trap(TrapClass::Bus, 3, CODE + 2);
    assert_eq!(rig.get("DEADD"), DENIED);
    rig = rig.set("PC", CODE).set("DATR", 0);
    rig.quiet(1);
    rig.expect_trap(TrapClass::Bus, 3, CODE + 2);
    assert_eq!(rig.get("DEADD"), 0x3000_0000);
}

#[test]
fn a_store_to_flash_is_denied() {
    let mut rig = Rig::new(&[ST_W, 0]).set("a2", FLASH);
    rig.quiet(1);
    rig.expect_trap(TrapClass::Bus, 3, CODE + 2);
}

#[test]
fn fetch_errors() {
    for (pc, flag) in [
        (0xF000_0000, 1 << 12),
        (0xC001_0000, 1),
        (0x3000_0000, 1 << 2),
    ] {
        let mut rig = Rig::new(&[]).set("PC", pc);
        rig.expect_trap(TrapClass::Bus, 1, pc);
        assert_eq!(rig.get("PSTR"), flag);
    }
}

#[test]
fn uncorrectable_memory_errors_name_their_source() {
    let mut rig = Rig::new(&[]);
    rig.bus.pspr.inject_error(PSPR, 2).unwrap();
    rig.expect_trap(TrapClass::Bus, 5, CODE);
    assert_eq!(rig.get("PIETR"), 1 | 1 << 3 | 1 << 11);
    assert_eq!(rig.get("PIEAR"), PSPR);

    for (addr, source) in [(0xD000_0010, 1 << 3), (0x8000_0010, 1 << 15)] {
        let mut rig = Rig::new(&[LD_W, 0]).set("a2", addr);
        rig.bus.dspr.inject_error(DSPR + 0x10, 1).unwrap();
        rig.bus.flash.inject_error(FLASH + 0x10, 1).unwrap();
        rig.quiet(1);
        rig.expect_trap(TrapClass::Bus, 6, CODE + 2);
        assert_eq!(rig.get("DIETR"), 1 | source | 1 << 11);
    }
}

#[test]
fn an_enabled_fpu_exception_traps_once() {
    const FZE: u32 = 1 << 20;
    const FZ: u32 = 1 << 28;
    let mut rig = Rig::new(&[DIV_F, DIV_F, 0])
        .set("d3", 0x3F80_0000)
        .set("d4", 0)
        .set("FPU_TRAP_CON", FZE);
    rig.quiet(1);
    rig.expect_trap(TrapClass::Bus, 4, CODE + 4);
    assert_eq!(rig.get("FPU_TRAP_CON"), FZE | FZ | 1);
    assert_eq!(rig.get("FPU_TRAP_PC"), CODE);
    assert_eq!(rig.get("FPU_TRAP_SRC1"), 0x3F80_0000);
    // Another exception is not captured until TCL clears the status.
    rig = rig.set("PC", CODE + 4);
    rig.quiet(2);
    assert!(rig.core.write_csfr(0xA000, FZE | 2).is_ok());
    assert_eq!(rig.get("FPU_TRAP_CON"), FZE);

    let mut rig = Rig::new(&[DIV_F, 0]).set("d3", 0x3F80_0000);
    rig.quiet(2);
}

#[test]
fn context_traps() {
    let class = TrapClass::Context;
    // The list runs out with the save area that LCX points to. The trap uses the next one.
    let rig = Rig::new(&[CALL_8]);
    let head = rig.get("FCX");
    let mut rig = rig.set("LCX", head);
    rig.expect_trap(class, 1, CODE + 8);
    assert_eq!(rig.get("SYSCON"), 1);
    assert_eq!(rig.get("FCX"), head + 2);
    // A plain jump to the vector is no trap.
    let mut rig = Rig::new(&[CALL_8]).set("BTV", CODE + 8 - 0x60);
    rig = rig.set("d15", 1);
    rig.quiet(1);

    Rig::new(&[CALL_8])
        .set("FCX", 0)
        .expect_trap(class, 4, CODE);
    Rig::new(&[RET])
        .set("PSW", 0xB81)
        .expect_trap(class, 5, CODE);
    Rig::new(&[RET])
        .set("PSW", 0xB81)
        .set("PCXI", 0x7_0200)
        .expect_trap(class, 6, CODE);
}

#[test]
fn a_save_area_outside_of_data_memory_is_a_context_trap() {
    for (link, flag) in [(0xF_0000, DSTR_CLE), (0x3_0001, DSTR_LBE)] {
        let mut rig = Rig::new(&[CALL_8]).set("FCX", link);
        rig.expect_trap(TrapClass::Context, 4, CODE);
        assert_eq!(rig.get("DSTR"), flag);
    }
}

#[test]
fn assertion_and_system_call() {
    let mut rig = Rig::new(&[TRAPV]).set("PSW", PSW_SUPERVISOR | 1 << 30);
    rig.expect_trap(TrapClass::Assertion, 1, CODE);
    Rig::new(&[TRAPV]).quiet(1);
    let mut rig = Rig::new(&[SYSCALL_5]).set("PSW", PSW_USER_0);
    rig.expect_trap(TrapClass::SystemCall, 5, CODE + 4);
}

#[test]
fn an_expired_timer_traps_when_temporal_protection_is_on() {
    const TPROTEN: u32 = 1 << 2;
    let mut rig = Rig::new(&[0; 32]).set("TPS_TIMER1", 5);
    rig.quiet(8);
    let mut rig = rig.set("SYSCON", TPROTEN);
    rig.quiet(5);
    rig.expect_trap(TrapClass::Bus, 7, CODE + 26);
    assert_eq!(rig.get("TPS_CON"), 1 << 16 | 1 << 1);
    let rig = rig.set("TPS_TIMER1", 0);
    assert_eq!(rig.get("TPS_CON"), 0);
}

#[test]
fn an_unmodeled_register_stops_the_run_without_a_trap() {
    for insn in [LD_W, ST_W] {
        let mut rig = Rig::new(&[insn]).set("a2", UNMODELED);
        let Event::Unsupported(what) = rig.run() else {
            panic!("no report");
        };
        assert!(
            what.contains("test register") && what.contains("F0003000"),
            "{what}"
        );
        assert_eq!(
            (rig.get("PC"), rig.get("DSTR"), rig.get("DATR")),
            (CODE, 0, 0)
        );
    }
}

/// Purpose: An endless loop at the vector of the context traps is one trap, not one in each round.
/// Requirements: None
/// Plans: 36@plans/20270101_152202_faster-cpu-execution.md
#[test]
fn loop_at_the_context_vector_is_no_new_trap() {
    const J_SELF: u32 = 0x003C; // j 0
    let rig = Rig::new(&[CALL_8]);
    let first = rig.get("FCX");
    let mut rig = rig.set("LCX", first);
    rig.place(BTV + 32 * TrapClass::Context as u32, &[J_SELF]);
    rig.expect_trap(TrapClass::Context, 1, CODE + 8);
    rig.quiet(3);
}
