//! Register sequences of the iLLD CCU6 drivers, with edge times calculated by hand. The module
//! clock is 100 MHz: one clock is 10 ns.
mod common;
use common::{Bench, NS, US};
use periph_timer::{Ccu6, Ccu6Unit};
use sim_periph::{Clock, Effect, Peripheral};
use tricore_memory::{BusErrorKind, Width};

const CLC: u32 = 0x00;
const MOSEL: u32 = 0x0C;
const PISEL0: u32 = 0x10;
const PISEL2: u32 = 0x14;
const T12: u32 = 0x20;
const T12PR: u32 = 0x24;
const T12DTC: u32 = 0x28;
const CC6R: u32 = 0x30;
const CC6SR: u32 = 0x40;
const T13: u32 = 0x50;
const T13PR: u32 = 0x54;
const CC63SR: u32 = 0x5C;
const CMPSTAT: u32 = 0x60;
const T12MSEL: u32 = 0x68;
const TCTR0: u32 = 0x70;
const TCTR2: u32 = 0x74;
const TCTR4: u32 = 0x78;
const MODCTR: u32 = 0x80;
const TRPCTR: u32 = 0x84;
const PSLR: u32 = 0x88;
const MCMOUTS: u32 = 0x8C;
const MCMOUT: u32 = 0x90;
const MCMCTR: u32 = 0x94;
const IS: u32 = 0xA0;
const ISR: u32 = 0xA8;
const INP: u32 = 0xAC;
const IEN: u32 = 0xB0;

const T12RS: u32 = 1 << 1;
const T12STR: u32 = 1 << 6;
const T13RS: u32 = 1 << 9;
const T13STR: u32 = 1 << 14;
const CENTER: u32 = 1 << 7;

fn bench() -> Bench<Ccu6> {
    let mut b = Bench::new(Ccu6::new(Ccu6Unit::Ccu60), Clock::Spb, 100_000_000);
    b.write(CLC, 0);
    b.now = 100 * NS;
    b
}
fn at(start: u64, edges: &[(u64, bool)]) -> Vec<(u64, bool)> {
    edges.iter().map(|(t, l)| (start + t * NS, *l)).collect()
}

/// `IfxCcu6_Timer` as in the code example CCU6_Interrupt_1, with a shorter period.
#[test]
fn t12_period_match_interrupt() {
    let mut b = bench();
    b.write(T12PR, 99);
    b.write(TCTR4, T12STR);
    // f / 4
    b.modify(TCTR0, 7, 2);
    b.modify(IEN, 1 << 7, 1 << 7);
    b.modify(INP, 3 << 10, 0);
    let start = b.now;
    b.write(TCTR4, T12RS);
    b.run(9_000 * NS);
    assert_eq!(b.services("SR0"), [start + 4_000 * NS, start + 8_000 * NS]);
    assert_eq!(b.read(T12), 25);
    assert_eq!(b.read(IS) & 1 << 7, 1 << 7);
    b.write(ISR, 1 << 7);
    assert_eq!(b.read(IS) & 1 << 7, 0);
    b.write(TCTR4, 1);
    b.run(1_000 * NS);
    assert_eq!(b.read(T12), 25);
    assert_eq!(b.read(TCTR0) & 1 << 4, 0);
}

#[test]
fn edge_aligned_pwm_with_coherent_update() {
    let mut b = bench();
    b.write(T12MSEL, 1);
    b.write(T12PR, 99);
    b.write(CC6SR, 75);
    b.write(MODCTR, 1);
    b.write(TCTR4, T12STR);
    let start = b.now;
    b.write(TCTR4, T12RS);
    b.run(1_500 * NS);
    b.write(CC6SR, 50);
    b.run(1_000 * NS);
    b.write(TCTR4, T12STR);
    b.run(1_000 * NS);
    let expected = [
        (750, true),
        (1_000, false),
        (1_750, true),
        (2_000, false),
        (2_750, true),
        (3_000, false),
        (3_500, true),
    ];
    assert_eq!(b.edges("CC60", start), at(start, &expected));
}

#[test]
fn zero_and_full_duty_have_no_edges() {
    for center in [0, CENTER] {
        for (compare, level) in [(0, 1), (100, 0), (150, 0)] {
            let mut b = bench();
            b.write(T12MSEL, 1);
            b.write(T12PR, 99);
            b.write(CC6SR, 40);
            b.write(MODCTR, 1);
            b.write(TCTR0, center);
            b.write(TCTR4, T12STR);
            b.write(TCTR4, T12RS);
            b.run(2_500 * NS);
            b.write(CC6SR, compare);
            b.write(TCTR4, T12STR);
            b.run(20_000 * NS);
            let settled = b.now - 15_000 * NS;
            assert_eq!(b.edges("CC60", settled), [], "compare {compare}");
            assert_eq!(b.read(CMPSTAT) & 1, level, "compare {compare}");
        }
    }
}

/// `IfxCcu6_PwmHl` as in CCU6_PWM_Generation_1: 20 kHz, center aligned, 25, 50 and 75 %.
#[test]
fn center_aligned_complementary_pwm_with_dead_time() {
    let mut b = bench();
    b.write(T12PR, 5_000 / 2 - 1);
    b.write(TCTR4, T12STR);
    b.write(TCTR0, CENTER);
    b.write(T12MSEL, 0x111);
    b.write(MODCTR, 1 << 7 | 0x3F);
    b.write(MCMCTR, 5 | 2 << 4);
    b.write(T12DTC, 7 << 8 | 50);
    b.write(PSLR, 0);
    b.write(CMPSTAT, 0x2A << 8);
    for (n, on_time) in [(0, 1_250), (1, 2_500), (2, 3_750)] {
        b.write(CC6SR + 4 * n, (5_000 - on_time) / 2);
    }
    b.write(MCMOUTS, 0x3F | 1 << 7);
    b.write(TCTR4, T12STR);
    let start = b.now;
    b.write(TCTR4, T12RS);
    b.events = 0;
    b.run(100 * US);
    // Two periods with six state changes, six ends of a dead time, one peak and one bottom.
    assert!(b.events <= 30, "{} events", b.events);
    // 25 %: 18.75 us to 31.25 us, and the rising edge 500 ns later.
    let cc60 = [
        (19_250, true),
        (31_250, false),
        (69_250, true),
        (81_250, false),
    ];
    assert_eq!(b.edges("CC60", start + 1), at(start, &cc60));
    let cout60 = [
        (18_750, false),
        (31_750, true),
        (68_750, false),
        (81_750, true),
    ];
    assert_eq!(b.edges("COUT60", start + 1), at(start, &cout60));
    let cc62 = [(6_750, true), (43_750, false)];
    assert_eq!(b.edges("CC62", start + 1)[..2], at(start, &cc62));
}

/// CCU6_ADC_1: a T12 period match starts T13 in single-shot mode, and T13 gives SR3.
#[test]
fn t13_runs_once_after_each_t12_period() {
    let mut b = bench();
    b.write(T12PR, 99);
    b.write(T13PR, 49);
    b.write(TCTR4, T12STR | T13STR);
    b.write(TCTR2, 1 << 1 | 5 << 2 | 1 << 5);
    b.write(IEN, 1 << 9);
    b.modify(INP, 3 << 12, 3 << 12);
    b.write(MOSEL, 6);
    let start = b.now;
    b.write(TCTR4, T12RS);
    b.run(2_700 * NS);
    assert_eq!(b.services("SR3"), [start + 1_500 * NS, start + 2_500 * NS]);
    assert_eq!(b.read(T13), 0);
    // SR3 to EVADC directly, and on TRIG0 through MOSEL.
    for source in [3, 4] {
        let count = |level| {
            let wanted = Effect::Trigger { source, level };
            b.log.iter().filter(|(_, e)| *e == wanted).count()
        };
        assert_eq!((count(true), count(false)), (2, 2), "source {source}");
    }
}

#[test]
fn t13_pwm_on_cout63() {
    let mut b = bench();
    b.write(T13PR, 99);
    b.write(CC63SR, 60);
    b.write(MODCTR, 1 << 15);
    b.write(TCTR4, T13STR);
    let start = b.now;
    b.write(TCTR4, T13RS);
    b.run(1_700 * NS);
    let expected = [(600, true), (1_000, false), (1_600, true)];
    assert_eq!(b.edges("COUT63", start), at(start, &expected));
}

/// CCU6_PWM_Capture_1: mode 4 stores T12 in CC60R at the rising and in CC60SR at the falling
/// edge of CC60INA.
#[test]
fn capture_of_both_edges() {
    let mut b = bench();
    b.write(T12PR, 0xFFFE);
    b.write(TCTR4, T12STR);
    b.write(T12MSEL, 4);
    b.write(IEN, 1);
    b.write(TCTR4, T12STR);
    b.write(TCTR4, T12RS);
    b.run(1_230 * NS);
    b.input("CC60INA", true);
    b.run(500 * NS);
    b.input("CC60INA", false);
    assert_eq!(b.read(CC6R), 123);
    assert_eq!(b.read(CC6SR), 173);
    assert_eq!(b.services("SR0").len(), 1);
    assert_eq!(b.read(IS) & 3, 3);
    // Mode 5 moves the old value to CC60R at each rising edge.
    b.write(T12MSEL, 5);
    b.run(270 * NS);
    b.input("CC60INA", true);
    assert_eq!((b.read(CC6R), b.read(CC6SR)), (173, 200));
}

#[test]
fn a_trap_switches_the_outputs_to_passive_until_the_next_period() {
    let mut b = bench();
    b.input("CTRAPA", true);
    b.write(T12MSEL, 1);
    b.write(T12PR, 99);
    b.write(CC6SR, 20);
    b.write(MODCTR, 1);
    b.write(TRPCTR, 1 << 15 | 1 << 8);
    b.write(IEN, 1 << 10);
    b.write(TCTR4, T12STR);
    let start = b.now;
    b.write(TCTR4, T12RS);
    b.run(500 * NS);
    b.input("CTRAPA", false);
    assert_eq!(b.read(IS) >> 10 & 3, 3);
    b.run(1_000 * NS);
    b.input("CTRAPA", true);
    assert_eq!(b.read(IS) >> 10 & 3, 2);
    b.run(1_000 * NS);
    let expected = [
        (200, true),
        (500, false),
        // The trap ends with the zero match at 2000 ns.
        (2_200, true),
    ];
    assert_eq!(b.edges("CC60", start), at(start, &expected));
    assert_eq!(b.services("SR1"), [start + 500 * NS]);
}

/// Block commutation as `IfxCcu6_PwmBc` sets it up, with the pattern change at the Hall event.
#[test]
fn hall_events_switch_the_pattern() {
    let mut b = bench();
    b.write(T12PR, 0xFFFE);
    b.write(T12DTC, 10 | 1 << 8);
    b.write(T12MSEL, 0x888);
    b.write(MCMCTR, 1);
    b.write(MODCTR, 1 << 7);
    b.write(IEN, 1 << 12 | 1 << 13 | 1 << 14);
    b.input("CCPOS0A", true);
    b.run(1_000 * NS);
    b.write(ISR, 0xFFFF);
    // Current 1, expected 3, output CC60. Then current 3, expected 2, output COUT61.
    b.write(MCMOUTS, 1 | 1 << 7 | 3 << 8 | 1 << 11 | 1 << 15);
    b.write(MCMOUTS, 1 << 3 | 2 << 8 | 3 << 11);
    b.write(TCTR4, T12STR | T12RS);
    b.log.clear();
    b.run(5_000 * NS);
    let start = b.now;
    b.input("CCPOS1A", true);
    b.run(1_000 * NS);
    // The noise filter of 10 clocks delays the sample.
    assert_eq!(b.edges("CC60", 0), at(start, &[(100, false)]));
    assert_eq!(b.edges("COUT61", 0), at(start, &[(100, true)]));
    assert_eq!(b.read(CC6R), 510);
    assert_eq!(b.read(T12), 90);
    assert_eq!(b.read(MCMOUT), 1 << 3 | 2 << 8 | 3 << 11);
    assert_eq!(b.read(CMPSTAT) >> 3 & 7, 3);
    // A pattern that is neither current nor expected stops the outputs.
    b.input("CCPOS2A", true);
    b.run(1_000 * NS);
    assert_eq!(b.read(IS) & 7 << 12, 7 << 12);
    assert_eq!(
        b.edges("COUT61", start + 200 * NS),
        at(start, &[(1_100, false)])
    );
}

#[test]
fn external_signals_start_and_count() {
    let mut b = bench();
    b.write(T12PR, 9);
    b.write(TCTR4, T12STR);
    // T12HRE is choice 4. Start on a rising edge.
    b.write(PISEL2, 1 << 6);
    b.write(TCTR2, 1 << 8);
    b.run(1_000 * NS);
    assert_eq!(b.read(T12), 0);
    b.input("T12HRE", true);
    b.run(70 * NS);
    assert_eq!(b.read(T12), 7);
    b.write(TCTR4, 1 | 1 << 2);
    // Count rising edges of the same input.
    b.write(PISEL2, 1 << 6 | 2 << 2);
    b.write(TCTR2, 0);
    b.write(TCTR4, T12RS);
    for _ in 0..12 {
        b.input("T12HRE", false);
        b.input("T12HRE", true);
    }
    assert_eq!(b.read(T12), 2);
    assert_eq!(b.read(PISEL0), 0);
}

#[test]
fn the_state_survives_a_round_trip() {
    let setup = || {
        let mut b = bench();
        b.write(T12MSEL, 1);
        b.write(T12PR, 99);
        b.write(CC6SR, 33);
        b.write(MODCTR, 1);
        b.write(TCTR4, T12STR);
        b.write(TCTR4, T12RS);
        b.run(1_210 * NS);
        b
    };
    let (mut a, mut b) = (setup(), setup());
    let image = a.model.save();
    b.model = Ccu6::new(Ccu6Unit::Ccu60);
    b.model.load(&image).expect("own image");
    a.run(5_000 * NS);
    b.run(5_000 * NS);
    assert_eq!(a.edges("CC60", 0), b.edges("CC60", 0));
    assert_eq!(a.model.save(), b.model.save());
}

#[test]
fn names_access_and_limits() {
    let mut b = bench();
    for name in [
        "CC60", "COUT63", "CC62IND", "CTRAPA", "CCPOS2D", "T12HRH", "T13HRA",
    ] {
        assert!(b.model.port(name).is_some(), "{name}");
    }
    assert_eq!(b.model.port("CC60INE"), None);
    assert_eq!(b.model.irq_line("SR4"), None);
    let kind = b.refused(T12MSEL, 9);
    assert!(matches!(kind, BusErrorKind::Unsupported { .. }));
    assert_eq!(b.refused(0x18, 0), BusErrorKind::Denied);
    b.call(|m, ctx| m.write(T12PR + 1, Width::Byte, 0x12, ctx))
        .expect("byte access");
    b.write(TCTR4, T12STR);
    assert_eq!(b.read(T12PR), 0x1200);
    let mut other = Bench::new(Ccu6::new(Ccu6Unit::Ccu61), Clock::Spb, 100_000_000);
    other.write(CLC, 0);
    assert_eq!(other.refused(MOSEL, 1), BusErrorKind::Denied);
}
