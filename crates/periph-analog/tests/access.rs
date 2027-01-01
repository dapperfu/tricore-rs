//! Register protection, kernel reset, access widths and saved state.
mod common;
use common::*;
use periph_analog::{Evadc, EvadcConfig};
use proptest::prelude::*;
use sim_kernel::SimTime;
use sim_periph::{Ctx, Peripheral, Requester, Token};
use tricore_memory::{BusErrorKind, MasterId, Width};

fn write_as(b: &mut Bench, who: Requester, offset: u32, data: u32) -> bool {
    b.call_as(who, |adc, ctx| adc.write(offset, Width::Word, data, ctx))
        .is_ok()
}

#[test]
fn endinit_and_master_protection() {
    let mut b = Bench::new();
    let closed = Requester {
        endinit_open: false,
        ..Requester::OPEN
    };
    let unsafe_ = Requester {
        safety_open: false,
        ..Requester::OPEN
    };
    for offset in [CLC, KRST0, KRST1, KRSTCLR] {
        assert!(!write_as(&mut b, closed, offset, 0), "{offset:#x}");
        assert!(write_as(&mut b, unsafe_, offset, 0), "{offset:#x}");
    }
    for offset in [ACCPROT0, ACCPROT1, ACCPROT2, ACCEN0] {
        assert!(!write_as(&mut b, unsafe_, offset, 0), "{offset:#x}");
    }
    b.w(ACCEN0, 1 << 2);
    let dma = Requester {
        master: MasterId(2),
        ..closed
    };
    assert!(!write_as(&mut b, closed, g(0, ANCFG), 0));
    assert!(write_as(&mut b, dma, g(0, ANCFG), 0));
}

#[test]
fn disabled_module_answers_only_system_registers() {
    let mut b = Bench::new();
    assert_eq!(b.r(CLC), 3);
    assert!(b.try_write(g(0, ANCFG), Width::Word, 0).is_err());
    assert_eq!(b.adc.peek(g(0, ANCFG), Width::Word), None);
    b.w(CLC, 8);
    assert_eq!(b.r(CLC), 8);
    assert_eq!(b.r(g(0, ALIAS)), 0x100);
}

#[test]
fn accprot_blocks_the_registers_of_the_driver_list() {
    // Word, bit for group 9, and registers that it protects.
    let cases: [(u32, u32, &[u32]); 4] = [
        (ACCPROT0, 9, &[chctr(0), chctr(15)]),
        (ACCPROT0, 25, &[ARBCFG, ARBPR, ICLASS0, SYNCTR]),
        (
            ACCPROT1,
            9,
            &[CEFLAG, CEVNP0, REFLAG, REVNP0, SEFLAG, SEVNP, SRACT],
        ),
        (ACCPROT1, 25, &[rcr(0), BOUND, res(0)]),
    ];
    for (protection, n, registers) in cases {
        let mut b = Bench::new();
        b.w(CLC, 0);
        b.w(protection, 1 << n);
        for &r in registers {
            assert!(b.try_write(g(9, r), Width::Word, 0).is_err(), "{r:#x}");
            b.w(g(8, r), 0);
        }
        b.w(g(9, ANCFG), 0);
        b.w(g(9, qinr(0)), 0);
    }
}

#[test]
fn absent_and_unmodeled_registers() {
    let mut b = Bench::new();
    b.w(CLC, 0);
    let kind = |b: &mut Bench, offset| {
        b.call(|adc, ctx| adc.read(offset, Width::Word, ctx))
            .unwrap_err()
            .kind
    };
    // Group 4, channel 8 of a primary group, fast compare channel 4 and a gap.
    for offset in [g(4, ARBCFG), g(0, chctr(8)), 0x3800, 0x10, 0x3FFC] {
        assert_eq!(kind(&mut b, offset), BusErrorKind::Denied, "{offset:#x}");
    }
    assert!(matches!(kind(&mut b, 8), BusErrorKind::Unsupported { .. }));
    for (offset, data) in [
        (g(0, 0x10), 1),
        (0x160, 1 << 8 | 1 << 15),
        (g(0, qctrl(0)), 1 << 28 | 1 << 31),
    ] {
        let error = b.try_write(offset, Width::Word, data).unwrap_err();
        assert!(matches!(error.kind, BusErrorKind::Unsupported { .. }));
    }
    for (offset, width) in [(g(0, ANCFG) + 1, Width::Half), (g(0, ANCFG), Width::Double)] {
        assert!(b.try_write(offset, width, 0).is_err());
    }
}

#[test]
fn partial_writes_touch_only_their_bytes() {
    let mut b = Bench::new();
    b.w(CLC, 0);
    b.w(g(0, BOUND), 0x0ABC_0123);
    b.try_write(g(0, BOUND) + 2, Width::Half, 0xF456).unwrap();
    b.try_write(g(0, BOUND), Width::Byte, 0x99).unwrap();
    assert_eq!(b.r(g(0, BOUND)), 0x0456_0199);
    assert_eq!(b.adc.peek(g(0, BOUND) + 1, Width::Byte), Some(0x01));
}

/// IfxEvadc_resetKernel.
#[test]
fn kernel_reset() {
    let mut b = Bench::running(&[0]);
    b.volts("G0CH1", 2_500_000);
    b.w(g(0, qinr(0)), 1 | 1 << 5);
    b.run(US);
    b.w(KRST1, 1);
    b.w(KRST0, 1);
    assert_eq!(b.poll(KRST0, |v| v & 2 != 0), 2);
    b.w(KRSTCLR, 1);
    assert_eq!(b.r(KRST0), 0);
    assert!(b.pending.is_empty());
    assert_eq!(b.r(CLC), 0, "the clock stays on");
    assert_eq!((b.r(g(0, ARBCFG)), b.r(g(0, resd(1)))), (0, 0));
    // The voltage at the pad is not part of the kernel.
    b.w(g(0, ARBCFG), 3);
    b.w(g(0, ARBPR), 1 << 24);
    b.w(g(0, qmr(0)), 1);
    b.w(g(0, qinr(0)), 1);
    assert_eq!(b.result(0, 0) & 0xFFFF, 2048);
}

#[test]
fn polling_is_steady_until_a_result_is_taken() {
    let mut b = Bench::running(&[0]);
    b.volts("G0CH0", 0);
    b.w(g(0, qinr(0)), 0);
    b.r(g(0, res(0)));
    assert!(b.adc.steady(g(0, res(0)), Width::Word));
    b.result(0, 0);
    assert!(!b.adc.steady(g(0, res(0)), Width::Word));
    b.r(g(0, res(0)));
    assert!(b.adc.steady(g(0, res(0)), Width::Word));
}

#[test]
fn saved_state_continues_a_conversion() {
    let mut b = Bench::running(&[0]);
    b.volts("G0CH1", 2_500_000);
    b.w(g(0, qinr(0)), 1);
    b.run(200_000);
    let mut copy = Bench::new();
    copy.adc.load(&b.adc.save()).unwrap();
    copy.now = b.now;
    copy.pending = b.pending.clone();
    assert_eq!(b.result(0, 1), copy.result(0, 1));
    assert_eq!(b.now, copy.now);
    assert_eq!(b.adc.save(), copy.adc.save());
    assert!(copy.adc.load(&[]).is_err());
    let mut other = Evadc::new(EvadcConfig::tc33x(5_000_000, 5_000_000));
    assert!(other.load(&b.adc.save()).is_err());
}

proptest! {
    /// Any access, input or event: no panic, and no event in the past.
    #[test]
    fn random_use_is_safe(steps in prop::collection::vec((0_u8..10, any::<u32>(), any::<u32>()), 1..200)) {
        let mut adc = Evadc::new(EvadcConfig::tc37x(5_000_000, 5_000_000));
        let mut ctx = Ctx::new(SimTime::from_ps(0));
        adc.clock_changed(sim_periph::Clock::Adc, sim_kernel::Rate::hz(160_000_000), &mut ctx);
        adc.write(CLC, Width::Word, 0, &mut ctx).unwrap();
        let mut now = 0;
        for (kind, a, v) in steps {
            now += u64::from(v % 1_000_000);
            let mut ctx = Ctx::new(SimTime::from_ps(now));
            let offset = a % 0x4000;
            match kind {
                0..4 => { let _ = adc.write(offset & !3, Width::Word, v, &mut ctx); }
                // Queues of group 0 get more attention.
                4 => { let _ = adc.write(g(0, 0x100) + ((a % 0x60) & !3), Width::Word, v, &mut ctx); }
                5 => { let _ = adc.read(offset, Width::Byte, &mut ctx); }
                6 => adc.event(Token(a % 128), &mut ctx),
                7 => adc.trigger((a % 600) as u16, v & 1 != 0, &mut ctx),
                8 => adc.analog_input(sim_periph::Port((a % 500) as u16), Some(i64::from(v)), &mut ctx),
                _ => { let _ = adc.write(CLC, Width::Word, 0, &mut ctx); }
            }
            for effect in ctx.effects() {
                if let sim_periph::Effect::Schedule { at, .. } = effect {
                    prop_assert!(at.as_ps() >= now);
                }
            }
        }
        let saved = adc.save();
        prop_assert!(adc.load(&saved).is_ok());
    }
}
