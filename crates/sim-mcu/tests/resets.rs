//! Resets by pins, watchdogs and the SMU. The programs are in `programs`.
mod rig;
use rig::{MS, Rig, US, at, link, near};
use sim_nets::Drive;

/// RSTSTAT bits (IfxScu_regdef.h).
const ESR0: u32 = 1;
const SMU: u32 = 1 << 3;

/// RSTSTAT of each start so far.
fn starts(rig: &Rig) -> Vec<u32> {
    let count = rig.word_at(0, 0xB000_0000);
    (1..=count)
        .map(|n| rig.word_at(0, 0xB000_0000 + 4 * n))
        .collect()
}
fn boots() -> Rig {
    Rig::new(&link(include_bytes!("programs/boots.o")))
}

/// RSTCON is 0x282 after a reset: ESR0 gives an application reset.
#[test]
fn a_low_esr0_pin_resets_the_device() {
    let mut rig = boots();
    rig.run_to(MS);
    assert_eq!(rig.word_at(0, 0xF003_60AC), 0b11, "SCU_IN");
    rig.mcu.drive("ESR0", Drive::strong(false)).unwrap();
    rig.run_to(MS + 100 * US);
    assert_eq!(rig.word_at(0, 0xF003_60AC), 0b10, "SCU_IN");
    rig.mcu.drive("ESR0", Drive::Released).unwrap();
    rig.run_to(MS + 200 * US);
    let starts = starts(&rig);
    assert_eq!(starts.len(), 2, "{:?}", rig.trace.resets);
    assert_eq!(starts[1] & 0xFFFF, ESR0);
}

/// Watchdog_1_KIT_TC375_LK: a watchdog without service resets the device, and after the second
/// reset the device stays in reset.
#[test]
fn watchdogs_without_service_reset_the_device_twice() {
    let mut rig = boots();
    // 4 * 16384 periods of fSPB = 100 / 3 MHz.
    rig.run_to(1_966 * US);
    assert_eq!(rig.trace.resets.len(), 1);
    rig.run_to(5 * MS);
    assert_eq!(starts(&rig).len(), 2);
    assert_eq!(starts(&rig)[1] & 0xFFFF, SMU);
    rig.run_to(50 * MS);
    let resets = &rig.trace.resets;
    assert_eq!(resets.len(), 3, "{resets:?}");
    assert!(resets[2].1.contains("stays in reset"), "{resets:?}");
    assert_eq!(starts(&rig).len(), 2);
    // ALM8[10], ALM8[16] and ALM8[17] in the alarm debug register.
    assert_eq!(rig.word_at(0, 0xF003_6A20), 1 << 10 | 1 << 16 | 1 << 17);

    rig.mcu.drive("PORST", Drive::strong(false)).unwrap();
    rig.run_to(51 * MS);
    rig.mcu.drive("PORST", Drive::Released).unwrap();
    rig.run_to(52 * MS);
    assert_eq!(starts(&rig).len(), 3);
}

/// The timers of the device begin when PORST goes high.
#[test]
fn a_held_device_does_not_count() {
    let mut rig = boots();
    rig.run_to(MS);
    rig.mcu.drive("PORST", Drive::strong(false)).unwrap();
    rig.run_to(21 * MS);
    rig.mcu.drive("PORST", Drive::Released).unwrap();
    rig.run_to(22 * MS);
    assert_eq!(starts(&rig).len(), 2);
    // STM0_TIM0 after 1 ms at 100 / 3 MHz: CCUCON0.STMDIV is 3 after a reset.
    near(rig.word_at(0, 0xB000_0040).into(), 33_333, 70);
    let released = rig.trace.resets.last().unwrap().0;
    assert!(released > at(21 * MS) && released < at(21 * MS + US));
}
