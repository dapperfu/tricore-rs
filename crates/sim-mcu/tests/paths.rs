//! Signals from one module over others to a CPU, each with a program of `programs`. The times and
//! values follow from the register values of the program and the clocks that it sets.
mod rig;
use rig::{MS, Rig, US, link, near};
use sim_nets::{Drive, Level, Strength};

fn volts(rig: &mut Rig, pad: &str, microvolts: i64) {
    let level = Level::Analog(microvolts);
    let strength = Strength::Strong;
    rig.mcu
        .drive(pad, Drive::Active { level, strength })
        .unwrap();
}

#[test]
fn timers_reach_the_cpu_and_the_converter() {
    let mut rig = Rig::new(&link(include_bytes!("programs/timers.o")));
    volts(&mut rig, "AN0", 1_650_000);
    volts(&mut rig, "AN8", 825_000);
    volts(&mut rig, "AN16", 412_500);
    rig.run_to(20 * MS);
    rig.no_trap();
    let counts = rig.address("counts");
    let mut first = Vec::new();
    for (pin, period) in [
        (0, 100),
        (1, 200),
        (2, 1_000),
        (3, 250),
        (4, 1_000),
        (5, 1_000),
    ] {
        let edges = rig.edges(&format!("P00.{pin}"));
        let count = rig.word_at(0, counts + 4 * pin);
        assert!(count > 9, "pin {pin} {count}");
        near(edges.len() as u64, count.into(), 1);
        // The other handlers and a conversion may delay one.
        for pair in edges[1..].windows(2) {
            near(pair[1].0 - pair[0].0, period * US, 2 * US);
        }
        let (start, end) = (edges[1].0, edges.last().unwrap().0);
        near(end - start, (edges.len() as u64 - 2) * period * US, 2 * US);
        first.push(start);
    }
    let results = rig.address("results");
    near((rig.word_at(0, results) & 0xFFFF).into(), 2048, 2);
    near((rig.word_at(0, results + 4) & 0xFFFF).into(), 1024, 2);
    near((rig.word_at(0, results + 8) & 0xFFFF).into(), 512, 2);
}

const MODE: u32 = 0xB000_0100;
const STARTS: u32 = 0xB000_0104;
const CAUSE: u32 = 0xB000_0108;
const SCU_EMSR: u32 = 0xF003_60FC;
const SMU_AEX: u32 = 0xF003_6870;

/// Runs `smu.s` with an action code for software alarm 0.
fn software_alarm(action: u8) -> Rig {
    let mut rig = Rig::new(&link(include_bytes!("programs/smu.o")));
    rig.mcu.load(MODE, &[action]).unwrap();
    rig.run_to(5 * MS);
    rig
}

/// SMU_Emergency_Stop_Alarm_1: interrupt set 0 also requests the emergency stop of the ports.
#[test]
fn an_smu_alarm_interrupts_the_cpu_and_stops_the_pins() {
    let rig = software_alarm(2);
    rig.no_trap();
    assert_eq!(rig.word("interrupts"), 1);
    assert_eq!(rig.word_at(0, SCU_EMSR) >> 16 & 3, 2, "SEMSF");
    assert!(!rig.mcu.pad("P00.5").unwrap().config.output_enable);
    // IRQ0STS and EMSSTS
    assert_eq!(rig.word_at(0, SMU_AEX), 1 << 11 | 1);
}

#[test]
fn an_smu_alarm_traps_the_cpu() {
    let rig = software_alarm(5);
    // The non-maskable interrupt is class 7 with TIN 0.
    assert_eq!(rig.trace.traps, [(0, 7, 0)]);
    assert_eq!(rig.word("trap_class"), 7);
    assert_eq!(rig.word("interrupts"), 0);
    assert!(rig.mcu.pad("P00.5").unwrap().config.output_enable);
}

/// ALM8[19] is the external emergency stop, and ALM7[20] an error on the peripheral bus.
#[test]
fn a_stop_pin_and_a_bus_error_give_smu_alarms() {
    let mut rig = Rig::new(&link(include_bytes!("programs/faults.o")));
    let (ag7, ag8) = (0xF003_69DC, 0xF003_69E0);
    volts(&mut rig, "P21.2", 3_300_000);
    rig.run_to(MS);
    assert_eq!((rig.word_at(0, ag7), rig.word_at(0, ag8)), (0, 0));
    volts(&mut rig, "P21.2", 0);
    rig.run_to(2 * MS);
    // A data access error on a load: class 4, TIN 2.
    assert_eq!(rig.trace.traps, [(0, 4, 2)]);
    assert_eq!(rig.word_at(0, ag8), 1 << 19);
    assert_eq!(rig.word_at(0, ag7), 1 << 20);
}

/// SMU_Reset_Alarm_1: RSTCON selects a system reset.
#[test]
fn an_smu_alarm_resets_the_device() {
    let rig = software_alarm(6);
    assert_eq!(rig.trace.resets.len(), 2, "{:?}", rig.trace.resets);
    assert_eq!(rig.word_at(0, STARTS), 2);
    assert_eq!(rig.word_at(0, CAUSE) & 0xFFFF, 1 << 3, "RSTSTAT.SMU");
    // ALM10[0] in the alarm debug register.
    assert_eq!(rig.word_at(0, 0xF003_6A28) & 1, 1);
}

/// PMS_Power_Down_Idle_1_KIT_TC375_LK.
#[test]
fn an_interrupt_ends_the_idle_mode() {
    let mut rig = Rig::new(&link(include_bytes!("programs/idle.o")));
    rig.run_to(MS);
    let before = rig.mcu.instructions(0);
    rig.run_to(20 * MS);
    rig.no_trap();
    // 65536 ticks of 30 ns are 1.966 ms.
    assert_eq!(rig.word("interrupts"), 10);
    assert_eq!(rig.word("wakes"), 10);
    // REQSLP is run again, and PMST shows the run mode.
    assert_eq!(rig.word("status") & 0x703, 0x100);
    let busy = rig.mcu.instructions(0) - before;
    assert!(busy < 10 * 200, "{busy}");
}

#[test]
fn the_mtu_clears_a_memory_and_program_flash_takes_a_page() {
    let mut rig = Rig::new(&link(include_bytes!("programs/memory.o")));
    let dlmu1 = 0xB001_0000;
    rig.mcu.load(dlmu1 - 4, &[0x5A; 4]).unwrap();
    rig.mcu.load(dlmu1, &[0x5A; 0x1_0000]).unwrap();
    rig.mcu.load(dlmu1 + 0x1_0000, &[0x5A; 4]).unwrap();
    let sector = 0xA050_0000;
    rig.mcu.load(sector - 4, &[0xA5; 0x4008]).unwrap();
    rig.run_to(MS);
    assert_eq!(rig.word("filled"), 1);
    for offset in [0, 0x8000, 0xFFFC] {
        assert_eq!(rig.word_at(0, dlmu1 + offset), 0, "{offset:X}");
    }
    assert_eq!(rig.word_at(0, dlmu1 - 4), 0x5A5A_5A5A);
    assert_eq!(rig.word_at(0, dlmu1 + 0x1_0000), 0x5A5A_5A5A);

    rig.run_to(2_000 * MS);
    rig.no_trap();
    assert_eq!(rig.word("busy") >> 3 & 1, 1);
    assert_eq!(rig.word("done"), 1);
    assert_eq!(rig.word_at(0, sector - 4), 0xA5A5_A5A5);
    assert_eq!(rig.word_at(0, sector + 0x4000), 0xA5A5_A5A5);
    assert_eq!(rig.word_at(0, sector + 0x3FFC), 0);
    for n in 0..4 {
        let page = sector + 0x20 + 8 * n;
        assert_eq!(rig.word_at(0, page), 0x1111_0000 + n);
        assert_eq!(rig.word_at(0, page + 4), 0x2222_0000 + n);
    }
}

/// Tables 249 and 250 of the TC37x manual: SCU:scu_cctrig0 is T12HRA and T13HRA of both units.
#[test]
fn the_scu_starts_both_ccu6_at_once() {
    let mut rig = Rig::new(&link(include_bytes!("programs/together.o")));
    rig.run_to(5 * MS);
    rig.no_trap();
    let edges = |pad| {
        let edges = rig.edges(pad);
        edges[edges.len().saturating_sub(20)..].to_vec()
    };
    let (first, second) = (edges("P02.0"), edges("P00.1"));
    assert_eq!(first.len(), 20, "{first:?}");
    assert_eq!(first, second);
    for pair in first.windows(2) {
        let low = !pair[0].1;
        near(
            pair[1].0 - pair[0].0,
            if low { 75 } else { 25 } * US,
            20_000,
        );
    }
}

/// All periods double, and only the one in which the clocks change is between the two.
#[test]
fn running_timers_follow_their_clocks() {
    let mut rig = Rig::new(&link(include_bytes!("programs/slower.o")));
    rig.run_to(20 * MS);
    rig.no_trap();
    // Lengths of whole periods, from one falling edge to the next. Both edges for the CPU.
    for (pad, period, count) in [
        ("P02.0", 100 * US, 100),
        ("P00.5", MS, 10),
        ("P00.6", 32_768 * 10_000, 30),
    ] {
        let edges = rig.edges(pad).into_iter().skip(2);
        let times: Vec<u64> = edges
            .filter(|(_, high)| pad == "P00.6" || !high)
            .map(|(time, _)| time)
            .collect();
        let periods: Vec<u64> = times.windows(2).map(|t| t[1] - t[0]).collect();
        let is = |length: u64, p: u64| length.abs_diff(p) < US;
        let fast = periods.iter().take_while(|p| is(**p, period)).count();
        let slow = periods.iter().rev().take_while(|p| is(**p, 2 * period));
        let slow = slow.count();
        assert!(
            fast > 3 && slow > 5 && periods.len() > count / 2,
            "{pad} {periods:?}"
        );
        assert!(fast + slow + 1 >= periods.len(), "{pad} {periods:?}");
        let between = periods[fast.min(periods.len() - 1)];
        assert!(
            between + US > period && between < 2 * period + US,
            "{pad} {between}"
        );
    }
    // CPU1 only runs its handler, CPU0 nothing.
    let done = (rig.mcu.instructions(0), rig.mcu.instructions(1));
    rig.run_to(30 * MS);
    assert_eq!(rig.mcu.instructions(0), done.0);
    let handlers = (rig.mcu.instructions(1) - done.1) / 15;
    assert!((10..40).contains(&handlers), "{handlers}");
}
