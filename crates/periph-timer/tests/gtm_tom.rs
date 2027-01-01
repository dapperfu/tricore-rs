//! Register sequences of the iLLD TOM drivers, with edge times calculated by hand.
//!
//! The GTM clock is 200 MHz. After reset the cluster dividers are 2, so the CMU gets 100 MHz and
//! one FXCLK0 edge comes each 10 ns.
mod common;
use common::{Bench, MS, NS, US};
use periph_timer::{Gtm, GtmDevice};
use sim_periph::{Clock, Effect, Peripheral};
use tricore_memory::{BusErrorKind, Width};

const CLC: u32 = 0x9_FD00;
const TOUTSEL: u32 = 0x9_FD60;
const CLK_EN: u32 = 0x300;
const FXCLK_ON: u32 = 2 << 22;

const CTRL: u32 = 0x00;
const SR0: u32 = 0x04;
const SR1: u32 = 0x08;
const CM0: u32 = 0x0C;
const CM1: u32 = 0x10;
const CN0: u32 = 0x14;
const STAT: u32 = 0x18;
const NOTIFY: u32 = 0x1C;
const IRQ_EN: u32 = 0x20;
const IRQ_MODE: u32 = 0x28;

const GLB_CTRL: u32 = 0x30;
const FUPD_CTRL: u32 = 0x38;
const ENDIS_CTRL: u32 = 0x70;
const ENDIS_STAT: u32 = 0x74;
const OUTEN_CTRL: u32 = 0x78;
const OUTEN_STAT: u32 = 0x7C;

const SL: u32 = 1 << 11;
const RST_CCU0: u32 = 1 << 20;
const TRIGOUT: u32 = 1 << 24;
const OSM: u32 = 1 << 26;

fn ch(tom: u32, channel: u32, reg: u32) -> u32 {
    0x8000 + 0x800 * tom + 0x40 * channel + reg
}
fn tgc(tom: u32, group: u32, reg: u32) -> u32 {
    0x8000 + 0x800 * tom + 0x200 * group + reg
}

fn bench() -> Bench<Gtm> {
    let mut b = Bench::new(Gtm::new(GtmDevice::Tc37x), Clock::Gtm, 200_000_000);
    b.write(CLC, 0);
    b.write(CLK_EN, FXCLK_ON);
    b.now = 100 * NS;
    b
}

/// `IfxGtm_Tom_Pwm_init` with synchronous update. TOUT14 selects TOM1 channel 4 with value 1.
fn pwm_init(b: &mut Bench<Gtm>, period: u32, duty: u32) {
    let pair = 2 * 4;
    b.modify(ch(1, 4, CTRL), 0xF800, SL);
    b.write(tgc(1, 0, FUPD_CTRL), 2 << pair | 2 << (16 + pair));
    b.modify(tgc(1, 0, ENDIS_CTRL), 3 << pair, 2 << pair);
    b.modify(tgc(1, 0, OUTEN_CTRL), 3 << pair, 2 << pair);
    b.modify(tgc(1, 0, GLB_CTRL), 3 << (16 + pair), 1 << (16 + pair));
    b.write(ch(1, 4, SR0), period);
    b.write(ch(1, 4, SR1), duty);
    b.modify(tgc(1, 0, GLB_CTRL), 3 << (16 + pair), 2 << (16 + pair));
    b.modify(TOUTSEL + 4, 0xF << 24, 1 << 24);
    b.write(tgc(1, 0, GLB_CTRL), 1);
}

#[test]
fn code_example_tom_pwm_drives_the_led_pin() {
    let mut b = bench();
    let start = b.now;
    pwm_init(&mut b, 50_000, 10);
    b.run(MS);
    let first = b.edges("TOUT14", start).into_iter().rfind(|e| e.0 == start);
    assert_eq!(first, Some((start, true)));
    // 50000 clocks of 10 ns are 500 us. 10 clocks are 100 ns.
    assert_eq!(
        b.edges("TOUT14", start + 1),
        [
            (start + 100 * NS, false),
            (start + 500 * US, true),
            (start + 500 * US + 100 * NS, false),
            (start + 1000 * US, true),
        ]
    );
}

#[test]
fn a_new_duty_cycle_starts_with_the_next_period() {
    let mut b = bench();
    let start = b.now;
    pwm_init(&mut b, 100, 25);
    b.run(1_500 * NS);
    // `IfxGtm_Tom_Pwm` users write the shadow registers while the update is off.
    b.write(tgc(1, 0, GLB_CTRL), 1 << 24);
    b.write(ch(1, 4, SR0), 200);
    b.run(1_000 * NS);
    b.write(ch(1, 4, SR1), 50);
    b.write(tgc(1, 0, GLB_CTRL), 2 << 24);
    b.run(3_000 * NS);
    // Two more old periods: the one at 2000 ns began while the update was off.
    let expected = [
        (1_000, true),
        (1_250, false),
        (2_000, true),
        (2_250, false),
        (3_000, true),
        (3_500, false),
        (5_000, true),
        (5_500, false),
    ]
    .map(|(t, level)| (start + t * NS, level));
    assert_eq!(b.edges("TOUT14", start + NS * 300), expected);
}

#[test]
fn zero_and_full_duty_have_no_edges() {
    for (duty, level) in [(0, false), (100, true), (101, true)] {
        let mut b = bench();
        pwm_init(&mut b, 100, 40);
        b.run(1_500 * NS);
        b.write(ch(1, 4, SR1), duty);
        b.run(5_000 * NS);
        let edges = b.edges("TOUT14", b.now - 4_900 * NS);
        assert!(edges.len() <= 1, "duty {duty}: {edges:?}");
        assert_eq!(b.read(ch(1, 4, STAT)), u32::from(level), "duty {duty}");
        let edges = b.edges("TOUT14", 2_200 * NS);
        assert!(edges.is_empty(), "duty {duty}: {edges:?}");
    }
}

#[test]
fn a_20_khz_pwm_uses_two_events_per_period() {
    let mut b = bench();
    pwm_init(&mut b, 5_000, 1_234);
    b.events = 0;
    b.run(100 * 50 * US);
    assert!(b.events <= 201, "{} events", b.events);
}

#[test]
fn the_counter_is_computed_from_time() {
    let mut b = bench();
    pwm_init(&mut b, 1_000, 500);
    b.run(1_234 * NS);
    assert_eq!(b.read(ch(1, 4, CN0)), 123);
    b.run(10_000 * NS);
    assert_eq!(b.read(ch(1, 4, CN0)), 123);
    // FXCLK1 is 16 times slower. The clock changes with the update at the period end.
    b.write(ch(1, 4, CTRL), SL | 1 << 12);
    b.run(8_766 * NS + 160 * 7 * NS);
    assert_eq!(b.read(ch(1, 4, CN0)), 7);
}

/// `IfxGtm_Tom_Timer_init` and `_run` with a base channel and a trigger channel.
#[test]
fn timer_with_trigger_channel() {
    let mut b = bench();
    let start = b.now;
    for n in [0, 1] {
        b.write(tgc(0, 0, GLB_CTRL), 2 << (16 + 2 * n));
    }
    b.write(ch(0, 0, CTRL), TRIGOUT);
    b.write(ch(0, 1, CTRL), SL | RST_CCU0);
    b.write(ch(0, 0, SR0), 400);
    // Trigger output rises at 100 and falls at 150.
    b.write(ch(0, 1, SR0), 100);
    b.write(ch(0, 1, SR1), 150);
    b.write(ch(0, 0, IRQ_MODE), 2);
    b.write(ch(0, 0, IRQ_EN), 1);
    b.write(tgc(0, 0, FUPD_CTRL), 0b1010);
    b.write(tgc(0, 0, GLB_CTRL), 1);
    b.write(tgc(0, 0, FUPD_CTRL), 0b0101);
    b.write(tgc(0, 0, OUTEN_STAT), 0b1010);
    // TOUT1 selects TOM0 channel 1 with value 4.
    b.write(TOUTSEL, 4 << 4);
    b.write(tgc(0, 0, ENDIS_CTRL), 0b1010);
    b.write(tgc(0, 0, GLB_CTRL), 1);
    b.run(8_900 * NS);
    let at = |ns: u64| start + ns * NS;
    assert_eq!(b.services("TOM0SR0"), [at(4_000), at(8_000)]);
    let edges: Vec<_> = b.edges("TOUT1", start + NS);
    assert_eq!(
        edges,
        [
            (at(1_000), true),
            (at(1_500), false),
            (at(5_000), true),
            (at(5_500), false),
        ]
    );
    assert_eq!(b.read(ch(0, 0, NOTIFY)) & 1, 1);
    b.write(ch(0, 0, NOTIFY), 1);
    assert_eq!(b.read(ch(0, 0, NOTIFY)) & 1, 0);
}

/// `IfxGtm_Tom_PwmHl` edge aligned, 100 % and 0 %: compare values above the period do not match.
#[test]
fn complementary_outputs_hold_their_level_at_full_duty() {
    let mut b = bench();
    b.write(ch(0, 0, CTRL), TRIGOUT);
    b.write(ch(0, 0, SR0), 100);
    b.write(ch(0, 0, CM0), 100);
    b.write(ch(0, 1, CTRL), RST_CCU0);
    b.write(ch(0, 1, CM0), 101);
    b.write(ch(0, 1, CM1), 2);
    b.write(ch(0, 1, SR0), 101);
    b.write(ch(0, 1, SR1), 2);
    b.write(TOUTSEL, 4 << 4);
    b.write(tgc(0, 0, GLB_CTRL), 0xAAAA << 16);
    b.write(tgc(0, 0, OUTEN_STAT), 0xA);
    b.write(tgc(0, 0, ENDIS_STAT), 0xA);
    b.run(10_000 * NS);
    // SL is 0, so the match with CM1 = 2 sets the output for good.
    assert!(b.edges("TOUT1", 200 * NS).is_empty());
    assert_eq!(b.read(ch(0, 1, STAT)), 1);
    // 30 %: high from 2 to 30. The write comes just after a period began.
    let begin = b.now;
    b.write(ch(0, 1, SR0), 30);
    b.run(3_000 * NS);
    let at = |ns: u64| begin + ns * NS;
    assert_eq!(
        b.edges("TOUT1", begin)[..3],
        [(at(1_300), false), (at(2_020), true), (at(2_300), false)]
    );
}

/// `IfxGtm_Pwm` center aligned: CM0 = 50 % of the period + 1, CM1 = CM0 - duty.
#[test]
fn center_aligned_pwm_is_symmetric() {
    let mut b = bench();
    let start = b.now;
    b.write(tgc(1, 0, GLB_CTRL), 0xAAAA << 16);
    for n in [4, 5] {
        let chain = if n == 4 { TRIGOUT } else { RST_CCU0 };
        b.write(ch(1, n, CTRL), SL | 1 << 18 | chain);
        b.write(ch(1, n, SR1), 31);
        b.write(ch(1, n, CM1), 31);
    }
    b.write(ch(1, 4, SR0), 51);
    b.write(ch(1, 4, CM0), 51);
    // TOUT14 is channel 4 and TOUT11 is channel 5 of TOM1.
    b.write(TOUTSEL + 4, 1 << 24 | 7 << 12);
    b.write(tgc(1, 0, OUTEN_CTRL), 0xA00);
    b.write(tgc(1, 0, ENDIS_CTRL), 0xA00);
    b.write(tgc(1, 0, GLB_CTRL), 1);
    b.run(2_000 * NS);
    // Up from 0 to 50 and down again: 100 clocks. Active while the counter is 31 or more, so
    // from clock 31 up to clock 70.
    let expected = [(310, true), (700, false), (1_310, true), (1_700, false)]
        .map(|(t, level)| (start + t * NS, level));
    assert_eq!(b.edges("TOUT14", start + NS), expected);
    assert_eq!(b.edges("TOUT11", start + NS), expected);
}

#[test]
fn a_one_shot_pulse_starts_with_a_write_of_the_counter() {
    let mut b = bench();
    b.write(ch(1, 4, CTRL), SL | OSM);
    b.write(ch(1, 4, CM0), 100);
    b.write(ch(1, 4, CM1), 30);
    b.write(TOUTSEL + 4, 1 << 24);
    b.write(tgc(1, 0, OUTEN_STAT), 2 << 8);
    b.write(tgc(1, 0, ENDIS_STAT), 2 << 8);
    b.run(5_000 * NS);
    assert!(b.edges("TOUT14", 200 * NS).is_empty());
    let start = b.now;
    b.write(ch(1, 4, CN0), 80);
    b.run(5_000 * NS);
    // 20 clocks of delay, then 30 clocks of pulse.
    assert_eq!(
        b.edges("TOUT14", start),
        [(start + 200 * NS, true), (start + 500 * NS, false)]
    );
    assert_eq!(b.read(ch(1, 4, CN0)), 0);
}

#[test]
fn a_time_base_match_starts_two_groups_together() {
    let mut b = bench();
    b.write(CLK_EN, 2);
    for (channel, group) in [(4, 0), (8, 1)] {
        b.write(ch(1, channel, CTRL), SL);
        b.write(ch(1, channel, CM0), 1_000);
        b.write(ch(1, channel, CM1), 500);
        b.write(tgc(1, group, ENDIS_CTRL), 0xAAAA);
        b.write(tgc(1, group, OUTEN_CTRL), 0xAAAA);
        b.write(tgc(1, group, 0x34), 1 << 24 | 100);
    }
    b.write(TOUTSEL + 4, 1 << 24 | 1);
    b.write(0x100, 1);
    b.write(0x104, 0);
    b.write(0x108, 0);
    let start = b.now;
    b.write(0x100, 2);
    b.run(3_000 * NS);
    assert_eq!(b.edges("TOUT14", start + 1)[0], (start + 1_000 * NS, true));
    assert_eq!(b.read(0x108), 300);
    assert_eq!(b.read(tgc(1, 0, 0x34)) >> 24, 0);
    assert_eq!(b.read(ch(1, 4, CN0)), 200);
    assert_eq!(b.read(ch(1, 8, CN0)), 200);
}

#[test]
fn level_mode_requests_once_until_the_flag_is_cleared() {
    let mut b = bench();
    b.write(ch(1, 4, CM0), 100);
    b.write(ch(1, 4, CM1), 50);
    b.write(ch(1, 4, IRQ_EN), 2);
    b.write(tgc(1, 0, ENDIS_STAT), 2 << 8);
    let start = b.now;
    b.run(2_700 * NS);
    assert_eq!(b.services("TOM1SR2"), [start + 500 * NS]);
    // ICM_IRQG_R6 bit 16 + 4.
    assert_eq!(b.read(0x618), 1 << 20);
    b.write(ch(1, 4, NOTIFY), 2);
    assert_eq!(b.read(0x618), 0);
    b.run(1_000 * NS);
    assert_eq!(b.services("TOM1SR2").len(), 2);
}

#[test]
fn the_global_divider_and_cluster_divider_scale_the_clocks() {
    let mut b = Bench::new(Gtm::new(GtmDevice::Tc37x), Clock::Gtm, 200_000_000);
    b.write(CLC, 0);
    // Cluster 0 at 200 MHz, times 2 / 5: 80 MHz or 12.5 ns.
    b.write(0xB0, 0xAA9);
    b.write(0x304, 5);
    b.write(0x304, 5);
    b.write(0x308, 2);
    b.write(CLK_EN, FXCLK_ON);
    b.write(ch(1, 4, CM0), 1_000);
    b.write(tgc(1, 0, ENDIS_STAT), 2 << 8);
    b.run(1_249 * NS);
    assert_eq!(b.read(ch(1, 4, CN0)), 99);
    b.run(NS);
    assert_eq!(b.read(ch(1, 4, CN0)), 100);
    // While a clock runs, the divider is locked.
    b.write(0x304, 9);
    assert_eq!(b.read(0x304), 5);
}

#[test]
fn dead_time_separates_the_two_outputs() {
    let mut b = bench();
    // CDTM1_DTM1 channel 0 serves TOM1 channel 4. TOUT14 is OUT, TOUT10 is OUT_N.
    let dtm = 0xE_4000 + 0x400 + 0x40;
    b.write(dtm, 2);
    b.write(dtm + 8, 1 << 3 | 1 << 7);
    b.write(dtm + 0x14, 5 | 8 << 16);
    b.modify(TOUTSEL + 4, 0xF << 8, 7 << 8);
    let start = b.now;
    pwm_init(&mut b, 100, 40);
    b.run(1_500 * NS);
    let at = |ns: u64| start + ns * NS;
    // FXCLK0: 5 clocks after the rising edge, 8 after the falling edge.
    assert_eq!(
        b.edges("TOUT14", at(1)),
        [
            (at(50), true),
            (at(400), false),
            (at(1_050), true),
            (at(1_400), false)
        ]
    );
    assert_eq!(
        b.edges("TOUT10", at(1)),
        [(at(480), true), (at(1_000), false), (at(1_480), true)]
    );
}

#[test]
fn adc_trigger_follows_the_selected_channel() {
    let mut b = bench();
    // ADC_TRIG0[1] with value 1 is TOM0 channel 6.
    b.write(0x9_FE40, 1 << 4);
    b.write(ch(0, 6, CTRL), SL);
    b.write(ch(0, 6, CM0), 100);
    b.write(ch(0, 6, CM1), 10);
    b.write(tgc(0, 0, OUTEN_STAT), 2 << 12);
    b.write(tgc(0, 0, ENDIS_STAT), 2 << 12);
    let start = b.now;
    b.log.clear();
    b.run(1_050 * NS);
    let triggers: Vec<_> = b
        .log
        .iter()
        .filter(|(_, e)| matches!(e, Effect::Trigger { .. }))
        .cloned()
        .collect();
    let trigger = |ns: u64, level| (start + ns * NS, Effect::Trigger { source: 1, level });
    assert_eq!(triggers, [trigger(100, false), trigger(1_000, true)]);
}

#[test]
fn the_state_survives_a_round_trip() {
    let mut a = bench();
    pwm_init(&mut a, 100, 40);
    a.run(1_234 * NS);
    let image = a.model.save();
    let mut b = bench();
    pwm_init(&mut b, 100, 40);
    b.run(1_234 * NS);
    b.model = Gtm::new(GtmDevice::Tc37x);
    b.model.load(&image).expect("own image");
    a.run(5_000 * NS);
    b.run(5_000 * NS);
    assert_eq!(a.edges("TOUT14", 0), b.edges("TOUT14", 0));
    assert_eq!(a.model.save(), b.model.save());
    assert!(Gtm::new(GtmDevice::Tc33x).load(&image).is_err());
}

#[test]
fn what_is_not_modeled_says_so() {
    let mut b = bench();
    for offset in [0x280, 0x400, 0x1_8000, 0x2_8000, 0x800, 0x200, 0xF_0000] {
        let kind = b.refused(offset, 0);
        assert!(
            matches!(kind, BusErrorKind::Unsupported { .. }),
            "{offset:#x}"
        );
    }
    // GTM_AEI_ADDR_XPT and GTM_AEI_STA_XPT of IfxGtm_reg.h
    for offset in [0x0C, 0x2C] {
        let read = b.call(|m, ctx| m.read(offset, Width::Word, ctx));
        let kind = read.expect_err("no model").kind;
        assert!(
            matches!(kind, BusErrorKind::Unsupported { .. }),
            "{offset:#x}"
        );
    }
    assert_eq!(b.refused(ch(3, 0, CTRL), 0), BusErrorKind::Denied);
    let half = b.call(|m, ctx| m.read(ch(0, 0, CN0), Width::Half, ctx));
    assert_eq!(half.expect_err("32 bit only").kind, BusErrorKind::Denied);
}

#[test]
fn names_resolve() {
    let gtm = Gtm::new(GtmDevice::Tc37x);
    assert!(gtm.port("TOUT0").is_some());
    assert_eq!(gtm.port("TOUT145"), None);
    assert_eq!(gtm.port("TIN0"), gtm.port("P02.0"));
    assert!(gtm.port("PDOUT1").is_some());
    assert!(gtm.irq_line("TOM2SR7").is_some());
    for (definition, short) in [
        ("TOM1_3", "TOM1SR3"),
        ("ATOM2_1", "ATOM2SR1"),
        ("TIM0_6", "TIM0SR6"),
    ] {
        assert!(gtm.irq_line(definition).is_some());
        assert_eq!(gtm.irq_line(definition), gtm.irq_line(short));
    }
    assert_eq!(gtm.irq_line("TOM3SR0"), None);
    assert!(gtm.irq_line("ATOM5SR3").is_some());
    assert!(gtm.irq_line("TIM5SR7").is_some());
}
