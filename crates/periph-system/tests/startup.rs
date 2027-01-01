//! Replays the register sequences of the iLLD start-up: `Ifx_Ssw_Tc0`, `IfxScuCcu_init` and the
//! supply monitor test. Expected clocks are those of the iLLD configuration comments.
mod common;
use common::*;
use periph_system::{Device, scu_port};
use sim_nets::Drive;
use sim_periph::{Clock, Effect, Peripheral, ResetKind};
use tricore_memory::{BusErrorKind, Width};

#[test]
fn runs_from_the_backup_clock_after_reset() {
    let b = Board::new(Device::tc37x());
    assert_eq!(b.mhz(Clock::Back), 100.0);
    for c in [
        Clock::Source0,
        Clock::Source1,
        Clock::Source2,
        Clock::Sri,
        Clock::Cpu(2),
    ] {
        assert_eq!(b.mhz(c), 100.0, "{c:?}");
    }
    assert_eq!(b.mhz(Clock::Osc), 0.0);
}

#[test]
fn reaches_the_default_clocks_of_tc37x() {
    let mut b = Board::new(Device::tc37x());
    b.ccu_initial_step();
    assert_eq!(b.mhz(Clock::Source0), 100.0);
    assert_eq!(b.mhz(Clock::Source1), 160.0);
    assert_eq!(b.mhz(Clock::Source2), 200.0);
    b.ccu_distribute(3);
    assert_eq!(b.mhz(Clock::Cpu(0)), 100.0);
    assert_eq!(b.ccu_throttle(), [150.0, 200.0, 300.0]);

    let expected = [
        (Clock::Osc, 20.0),
        (Clock::Source0, 300.0),
        (Clock::Sri, 300.0),
        (Clock::Cpu(0), 300.0),
        (Clock::Cpu(1), 300.0),
        (Clock::Cpu(2), 300.0),
        (Clock::Spb, 100.0),
        (Clock::Stm, 100.0),
        (Clock::Bbb, 150.0),
        (Clock::Fsi, 100.0),
        (Clock::Fsi2, 300.0),
        (Clock::Gtm, 200.0),
        (Clock::Can, 80.0),
        (Clock::AsclinFast, 200.0),
        (Clock::AsclinSlow, 80.0),
        (Clock::Qspi, 200.0),
        (Clock::Adc, 160.0),
        (Clock::Msc, 160.0),
        (Clock::I2c, 100.0),
        (Clock::Geth, 150.0),
    ];
    for (clock, mhz) in expected {
        assert_eq!(b.mhz(clock), mhz, "{clock:?}");
    }
    assert!(b.log.is_empty(), "{:?}", b.log);
}

#[test]
fn reaches_the_default_clocks_of_the_other_devices() {
    for (device, cpus) in [(Device::tc33x(), 1), (Device::tc39x(), 6)] {
        let mut b = Board::new(device);
        b.ccu_init(cpus);
        assert_eq!(b.mhz(Clock::Cpu(cpus as u8 - 1)), 300.0);
        assert_eq!(b.mhz(Clock::Spb), 100.0);
        assert_eq!(b.mhz(Clock::Stm), 100.0);
        assert_eq!(b.mhz(Clock::Msc), if cpus > 1 { 160.0 } else { 0.0 });
    }
}

/// Phases 1 to 6 of `Ifx_Ssw_Tc0.c` as far as they touch these modules.
#[test]
fn start_up_software_finishes_without_an_alarm() {
    let mut b = Board::new(Device::tc37x());
    // Ifx_Ssw_isApplicationReset: a cold power-on shows STBYR and PORST
    assert_eq!(b.rd(Scu, RSTSTAT), 0x1001_0000);

    // IfxScuLbist_isDone and evaluateResult
    assert_eq!(b.rd(Scu, 0x164) >> 28 & 1, 1);
    assert_eq!(b.rd(Scu, 0x170), 0x0F13_2FFA);
    monbist(&mut b);

    let cpu = b.password(wdtcpu(0));
    let safety = b.password(WDTS);
    b.set_endinit(wdtcpu(0), cpu);
    b.set_endinit(WDTS, safety);
    b.ccu_init(3);
    for _ in 0..2 {
        b.set_watchdog_disable(wdtcpu(0), cpu, 1);
        b.set_watchdog_disable(WDTS, safety, 1);
        // The C initialization takes longer than a watchdog period.
        b.advance(us(700_000));
        b.set_watchdog_disable(WDTS, safety, 0);
        b.set_watchdog_disable(wdtcpu(0), cpu, 0);
    }
    // The temperature measurements go on during the start-up.
    b.services(Pms);
    assert!(b.log.is_empty(), "{:?}", b.log);
    // Both watchdogs run in normal mode: no error, not disabled, no time-out mode.
    assert_eq!(b.rd(Scu, wdtcpu(0) + 8) & 0x1F, 0);
    assert_eq!(b.rd(Scu, WDTS + 8) & 0x1F, 0);
}

/// `Ifx_Ssw_Monbist`
fn monbist(b: &mut Board) {
    let pw = (b.rd(Scu, SEICON0) >> 2 & 0x3FFF) ^ 0x3F;
    b.clear_global_safety(pw);
    b.wr(Pms, 0x19C, 0x4000_0001);
    b.wr(Pms, 0x198, 0x4000_0002);
    b.wr(Pms, 0x070, 0x2000_0000);
    b.poll(0x1000, |b| b.rd(Pms, 0x070) == 0x2000_0000);
    b.wr(Pms, 0x068, 0x00A5_A5A5);
    b.poll(0x1000, |b| b.rd(Pms, 0x068) == 0x00A5_A5A5);
    let v = b.rd(Pms, 0x074);
    b.wr(Pms, 0x074, v & !0xFFF);
    b.wr(Pms, 0x1A4, 0x4000_0000);
    b.wr(Pms, 0x1A8, 0x4000_0000);
    let v = b.rd(Pms, 0x19C);
    b.wr(Pms, 0x19C, v | 0x4000_0008);
    b.wr(Pms, 0x188, 0xFFF0);
    b.wr(Pms, 0x18C, 0x1_FFFF);
    b.wr(Pms, 0x070, 0);
    b.wr(Pms, 0x198, 0x4000_0001);
    assert_eq!(b.rd(Pms, 0x190) & 0xC, 0x4, "the test runs");
    b.poll(0x1000, |b| b.rd(Pms, 0x190) & 0xC == 0x8);
    b.wr(Pms, 0x19C, 0x4000_0000);
    b.set_global_safety(pw);
    // TSTOK set, SMUERR and PMSERR clear
    assert_eq!(b.rd(Pms, 0x190) & 0x31, 1);
}

/// `IfxPmsEvr_runInitSequence` acts only when EVRC is in use.
#[test]
fn regulator_update_completes() {
    let mut d = Device::tc37x();
    d.evr_status |= 1;
    let mut b = Board::new(d);
    assert_eq!(b.rd(Pms, 0x02C) & 1, 1);
    b.set_endinit(WDTS, 0x3C);
    assert_eq!(
        b.try_write(Pms, 0x10C, 1).unwrap_err().kind,
        BusErrorKind::Denied,
    );
    b.clear_global_safety(0x3C);
    b.wr(Pms, 0x10C, 0x0123_4567);
    b.field(Pms, 0x108, 30, 1, 1);
    b.set_global_safety(0x3C);
    b.poll(0x1000, |b| b.rd(Pms, 0x108) >> 30 & 1 == 0);
    assert_eq!(b.rd(Pms, 0x10C), 0x0123_4567);
}

#[test]
fn an_update_takes_effect_only_after_the_handshake() {
    let mut b = Board::new(Device::tc37x());
    b.clear_endinit(WDTS, 0x3C);
    let v = b.rd(Scu, CCUCON0);
    // STMDIV 1 without UP
    b.wr(Scu, CCUCON0, v & !0xF | 1);
    b.advance(us(10));
    let before = b.mhz(Clock::Stm);
    assert!((before - 100.0 / 3.0).abs() < 1e-9);
    b.wr(Scu, CCUCON0, v & !0xF | 1 | 1 << 30);
    assert_eq!(
        b.rd(Scu, CCUCON0) >> 30,
        0b10,
        "LCK is set and UP reads zero"
    );
    b.advance(us(10));
    assert_eq!(b.rd(Scu, CCUCON0) >> 31, 0);
    assert_eq!(b.mhz(Clock::Stm), 100.0);
}

#[test]
fn cpu_divider_low_power_divider_and_external_clocks() {
    let mut b = Board::new(Device::tc37x());
    b.ccu_init(3);
    b.clear_endinit(WDTS, 0x3C);
    // 300 MHz * (64 - 32) / 64
    b.wr(Scu, CCUCON6 + 4, 32);
    assert_eq!(b.mhz(Clock::Cpu(1)), 150.0);
    assert_eq!(b.mhz(Clock::Cpu(0)), 300.0);
    // IfxScuCcu_configureExternalClock: fSPB / (2 * (1024 - 1019)) = 10 MHz at EXTCLK0
    b.wr(Scu, 0x38, 1 << 14 | 1019);
    b.wr(Scu, 0x3C, 1);
    assert_eq!(b.mhz(Clock::Reference1), 10.0);
    // A rising edge now, then an edge every 50 ns.
    let level = |high| {
        let port = scu_port::EXTCLK0;
        let drive = Drive::strong(high);
        (Scu, Effect::Output { port, drive })
    };
    b.log.clear();
    b.advance(200_000);
    assert_eq!(
        b.log,
        [level(false), level(true), level(false), level(true)]
    );
    // EXTCLK1: fSPB / (3 + 1)
    b.wr(Scu, 0x3C, 1 << 16 | 3 << 24);
    assert_eq!(b.mhz(Clock::Reference2), 25.0);
    assert_eq!(b.mhz(Clock::Reference1), 0.0);
    let last = b
        .log
        .iter()
        .rfind(|(_, e)| matches!(e, Effect::Output { port, .. } if *port == scu_port::EXTCLK0));
    assert_eq!(last, Some(&level(false)), "a disabled output is low");
    // LPDIV 1: fsource0 / 30
    let v = b.rd(Scu, CCUCON0);
    b.wr(Scu, CCUCON0, v | 1 << 12 | 1 << 30);
    b.advance(us(1));
    assert_eq!(b.mhz(Clock::Sri), 10.0);
    assert_eq!(b.mhz(Clock::Spb), 10.0);
}

#[test]
fn pll_does_not_lock_without_a_crystal_or_outside_the_dco_range() {
    let mut d = Device::tc37x();
    d.crystal_hz = 0;
    let mut none = Board::new(d);
    let mut fast = Board::new(Device::tc37x());
    for (b, ndiv) in [(&mut none, 29), (&mut fast, 44)] {
        b.clear_endinit(WDTS, 0x3C);
        // 20 MHz * 45 = 900 MHz is above the 800 MHz of the data sheet.
        b.wr(Scu, SYSPLLCON0, 1 << 30 | 1 << 16 | ndiv << 9);
        b.advance(us(1_000));
        assert_eq!(b.rd(Scu, SYSPLLSTAT) & 4, 0);
    }
    assert_eq!(none.rd(Scu, OSCCON) & 0x102, 0);
}

#[test]
fn system_and_application_reset_keep_what_they_must() {
    let mut b = Board::new(Device::tc37x());
    b.ccu_init(3);
    // IfxScuRcu_performReset for an application reset with user information
    b.clear_endinit(WDTS, 0x3C);
    let v = b.rd(Scu, RSTCON);
    b.wr(Scu, RSTCON, v & !(3 << 8) | 2 << 8);
    b.clear_endinit(wdtcpu(0), 0x3C);
    b.wr(Scu, 0x64, 0xCAFE_0000);
    b.wr(Scu, 0x60, 2);
    assert_eq!(b.resets(), [ResetKind::Application]);
    b.reset(ResetKind::Application);
    // SW, next to the sticky STBYR and PORST
    assert_eq!(b.rd(Scu, RSTSTAT), 0x1001_0010);
    assert_eq!(b.rd(Scu, 0x64) >> 16, 0xCAFE);
    assert_eq!(b.rd(Scu, CCUCON0) >> 28 & 3, 1);
    assert_eq!(b.mhz(Clock::Cpu(0)), 300.0);

    b.clear_endinit(WDTS, 0x3C);
    b.wr(Scu, RSTCON, 1 << 8);
    b.clear_endinit(wdtcpu(0), 0x3C);
    b.wr(Scu, 0x64, 2);
    b.wr(Scu, 0x60, 2);
    assert_eq!(b.resets(), [ResetKind::System]);
    b.reset(ResetKind::System);
    assert_eq!(b.rd(Scu, RSTSTAT), 0x10, "CLRC removed the power-on causes");
    assert_eq!(b.mhz(Clock::Cpu(0)), 100.0);
}

#[test]
fn protection_and_reserved_offsets() {
    let mut b = Board::new(Device::tc37x());
    b.set_endinit(wdtcpu(0), 0x3C);
    b.set_endinit(WDTS, 0x3C);
    let denied = [CCUCON0, SYSPLLSTAT, 0x5C, 0x54, 0xF0, 0x140];
    for off in denied {
        let e = b.try_write(Scu, off, 0).unwrap_err();
        assert_eq!(e.kind, BusErrorKind::Denied, "{off:#x}");
    }
    assert!(b.try_read(Scu, 0x54).is_err());
    // ID is known to exist, but not its value.
    let e = b.try_read(Scu, 0x08).unwrap_err();
    assert!(matches!(e.kind, BusErrorKind::Unsupported { .. }));
    // SYSCON.RAMINTM and SETLUDIS. The other bits stay usable.
    for bits in [1 << 2, 1 << 3, 1 << 4] {
        let e = b.try_write(Scu, 0x7C, bits).unwrap_err();
        assert!(matches!(e.kind, BusErrorKind::Unsupported { .. }));
    }
    b.wr(Scu, 0x7C, 0x101);
    assert_eq!(b.rd(Scu, 0x7C), 0x101);
    // WDTCPU3 and CCUCON9 do not exist on a TC37x.
    assert!(b.try_read(Scu, wdtcpu(3)).is_err());
    assert!(b.try_read(Scu, 0x8C).is_err());
    // The appendices list these although the CPUs are missing.
    assert!(b.try_read(Scu, 0xDC).is_ok(), "PMCSR5");
    let mut small = Board::new(Device::tc33x());
    assert!(small.try_read(Scu, 0x84).is_ok(), "CCUCON7");
    assert!(small.try_read(Scu, 0x88).is_err(), "CCUCON8");
    // Byte access reads its lane.
    let hi = b.call(Scu, |p, ctx| p.read(CCUCON2 + 3, Width::Byte, ctx));
    assert_eq!(hi, Ok(0x07));
    assert_eq!(b.scu.peek(CCUCON2, Width::Word), Some(0x0700_0101));
}
