//! Watchdog protocol and timing. Times are computed by hand from the input clock fSPB / 16384.
mod common;
use common::*;
use periph_system::Device;
use periph_system::signal::{scu_sink, scu_source};
use sim_periph::{Clock, Effect, ResetKind};
use tricore_memory::BusErrorKind;

/// ALM8[10], and ALM8[17] for any watchdog (TC37x manual, table of the alarms of group 8).
const ALARM0: [(u16, bool); 4] = [
    (scu_source::ALARM_WATCHDOG, true),
    (scu_source::ALARM_WATCHDOG, false),
    (scu_source::ALARM_ANY_WATCHDOG, true),
    (scu_source::ALARM_ANY_WATCHDOG, false),
];
const SR: u32 = 8;

/// A device with the default clocks and closed watchdogs.
fn running() -> Board {
    let mut b = Board::new(Device::tc37x());
    b.ccu_init(3);
    b.set_endinit(wdtcpu(0), 0x3C);
    b
}

#[test]
fn time_out_after_reset_without_service() {
    let mut b = Board::new(Device::tc37x());
    assert!((b.mhz(Clock::Spb) - 100.0 / 3.0).abs() < 1e-9);
    // 4 * 16384 periods of 30 ns are 1966.08 us.
    b.advance(1_966_079_000);
    assert!(b.log.is_empty());
    b.advance(2_000);
    let t = b.triggers(Scu);
    assert!(t.starts_with(&ALARM0));
    assert!(t.contains(&(scu_source::ALARM_WATCHDOG_SAFETY, true)));
    assert_eq!(
        b.rd(Scu, wdtcpu(0) + SR) & 0x12,
        0x12,
        "overflow in time-out mode"
    );
}

#[test]
fn normal_mode_period() {
    let mut b = running();
    // The safety watchdog would overflow every 655 us with its reload value after reset.
    b.set_watchdog_disable(WDTS, 0x3C, 1);
    // changeCpuWatchdogReload: 0xFFCE is 50 steps of 163.84 us, 8.192 ms.
    let con0 = wdtcpu(0);
    b.wr(Scu, con0, 1 | 0x3C << 2 | 0xFFFC << 16);
    b.wr(Scu, con0, 3 | 0x3C << 2 | 0xFFCE << 16);
    let start = b.now;
    b.advance(163_840_000 * 10);
    assert_eq!(b.rd(Scu, con0 + SR) >> 16, 0xFFCE + 10);
    b.advance(8_191_999_000 - b.now.since(start).unwrap());
    assert!(b.triggers(Scu).is_empty());
    b.advance(2_000);
    assert_eq!(b.triggers(Scu), ALARM0);
    // A service clears the error.
    b.set_endinit(con0, 0x3C);
    assert_eq!(b.rd(Scu, con0 + SR) & 2, 0);
}

#[test]
fn password_changes_and_wrong_passwords() {
    let mut b = running();
    let con0 = wdtcpu(0);
    // changeCpuWatchdogPassword
    b.wr(Scu, con0, 1 | 0x3C << 2 | 0xFFFC << 16);
    b.wr(Scu, con0, 3 | 0x1234 << 2 | 0xFFFC << 16);
    assert_eq!(b.password(con0), 0x1234);
    assert!(b.triggers(Scu).is_empty());

    let wrong = [
        1 | 0x3C << 2 | 0xFFFC << 16,   // old password
        1 | 0x1234 << 2 | 0xFFFB << 16, // wrong reload value
        0x1234 << 2 | 0xFFFC << 16,     // ENDINIT clear in a password access
        3 | 0x3C << 2 | 0xFFFC << 16,   // check access with the old password
    ];
    for w in wrong {
        b.wr(Scu, con0, w);
        assert_eq!(b.triggers(Scu), ALARM0, "{w:#x}");
        assert_eq!(b.rd(Scu, con0) & 3, 3, "still locked");
    }
    assert_eq!(b.rd(Scu, con0 + SR) & 1, 1);
    // A right check access raises no alarm.
    b.wr(Scu, con0, 3 | 0x1234 << 2 | 0xFFFC << 16);
    assert!(b.triggers(Scu).is_empty());
}

#[test]
fn requests_of_con1_wait_for_endinit() {
    let mut b = running();
    let con0 = wdtcpu(0);
    assert!(b.try_write(Scu, con0 + 4, 8).is_err(), "CON1 is protected");
    b.clear_endinit(con0, 0x3C);
    b.wr(Scu, con0 + 4, 1 << 3 | 1 << 2);
    assert_eq!(b.rd(Scu, con0 + SR) & 0xC, 0);
    b.set_endinit(con0, 0x3C);
    assert_eq!(b.rd(Scu, con0 + SR) & 0xC, 0xC);
    b.advance(us(1_000_000));
    assert!(!b.triggers(Scu).contains(&ALARM0[0]));
    // Automatic passwords have no model.
    b.clear_endinit(con0, 0x3C);
    let e = b.try_write(Scu, con0 + 4, 1 << 7).unwrap_err();
    assert!(matches!(e.kind, BusErrorKind::Unsupported { .. }));
}

#[test]
fn each_cpu_has_its_own_protection() {
    let mut b = running();
    b.set_endinit(WDTS, 0x3C);
    b.clear_endinit(wdtcpu(0), 0x3C);
    b.wr(Scu, 0x5C, 1);
    b.cpu = 1;
    assert!(b.try_write(Scu, 0x5C, 2).is_err(), "ARSTDIS from CPU1");
    assert!(b.try_write(Scu, wdtcpu(0), 0).is_err(), "WDTCPU0 from CPU1");
    b.clear_endinit(wdtcpu(1), 0x3C);
    b.wr(Scu, 0x5C, 2);
    assert_eq!(b.rd(Scu, 0x5C), 2);
}

#[test]
fn global_endinit_opens_for_all_cpus_and_times_out() {
    let mut b = running();
    b.cpu = 2;
    // changeGlobalEndinitPassword, then clearGlobalEndinit with the new one
    b.wr(Scu, EICON0, 0xFFFC << 16 | 0x3C << 2);
    b.wr(Scu, EICON0, 0xFFFC << 16 | 0x2AAA << 2 | 1);
    assert_eq!((b.rd(Scu, EICON0) >> 2 & 0x3FFF) ^ 0x3F, 0x2AAA);
    assert!(b.try_write(Scu, 0x5C, 4).is_err());
    b.wr(Scu, EICON0, 0xFFFC << 16 | 0x2AAA << 2);
    b.wr(Scu, 0x5C, 4);
    assert!(b.triggers(Scu).is_empty());
    // 4 * 16384 periods of 10 ns
    b.advance(655_360_000);
    let alarm = scu_source::ALARM_GLOBAL_ENDINIT;
    assert!(b.triggers(Scu).contains(&(alarm, true)));
    assert_eq!(b.rd(Scu, EICON0 + 8) & 2, 2);
}

/// README of Watchdog_1_KIT_TC375_LK: after two application resets by the SMU the device stays in
/// reset until a system or power-on reset. WDTSCON1.CLRIRF clears the record of the first.
#[test]
fn a_second_reset_by_the_smu_holds_the_device() {
    let smu = |b: &mut Board| {
        b.log.clear();
        b.call(Scu, |p, ctx| p.trigger(scu_sink::SMU_RESET, true, ctx));
        b.reset(ResetKind::Application);
        b.log.iter().any(|(_, e)| {
            matches!(
                e,
                Effect::CpuControl {
                    cpu: 0,
                    halted: true,
                    ..
                }
            )
        })
    };
    let mut b = Board::new(Device::tc37x());
    assert!(!smu(&mut b));
    assert!(smu(&mut b));
    // Nothing runs on that could reset the device again.
    b.log.clear();
    b.advance(us(10_000));
    assert!(b.triggers(Scu).is_empty());

    b.reset(ResetKind::System);
    assert!(!smu(&mut b));
    b.clear_endinit(WDTS, 0x3C);
    b.field(Scu, WDTS + 4, 0, 1, 1);
    b.set_endinit(WDTS, 0x3C);
    assert_eq!(b.rd(Scu, WDTS + 4) & 1, 0);
    assert!(!smu(&mut b));
    assert!(smu(&mut b));
}
