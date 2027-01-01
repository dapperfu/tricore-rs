//! Register sequences of the iLLD TIM driver. CMU_CLK0 is 100 MHz: one count is 10 ns.
mod common;
use common::{Bench, NS};
use periph_timer::{Gtm, GtmDevice};
use sim_periph::{Clock, Peripheral};
use tricore_memory::BusErrorKind;

const GPR0: u32 = 0x00;
const GPR1: u32 = 0x04;
const CNT: u32 = 0x08;
const ECNT: u32 = 0x0C;
const CNTS: u32 = 0x10;
const TDUV: u32 = 0x18;
const FLT_RE: u32 = 0x1C;
const FLT_FE: u32 = 0x20;
const CTRL: u32 = 0x24;
const NOTIFY: u32 = 0x2C;
const IRQ_EN: u32 = 0x30;
const IRQ_MODE: u32 = 0x38;
const IN_SRC: u32 = 0x1078;

const EN: u32 = 1;
const DSL: u32 = 1 << 13;
const ISL: u32 = 1 << 14;
const FLT_EN: u32 = 1 << 16;
/// CNTS and CNT as inputs of GPR0 and GPR1.
const OWN: u32 = 0xF << 8;

fn ch(n: u32, reg: u32) -> u32 {
    0x1000 + 0x80 * n + reg
}

fn bench() -> Bench<Gtm> {
    let mut b = Bench::new(Gtm::new(GtmDevice::Tc37x), Clock::Gtm, 200_000_000);
    b.write(0x9_FD00, 0);
    b.write(0x300, 2);
    b.now = 100 * NS;
    b
}
/// TIM0 channel 0 on P02.0, which is choice 2, as in the code example GTM_TIM_Capture_1.
fn connect(b: &mut Bench<Gtm>) {
    b.write(IN_SRC, 1 << 2);
    b.write(IN_SRC, 1);
    b.modify(0x9_FD40, 0xF, 2);
}
/// High for `high` ns, then low for `low` ns.
fn pulse(b: &mut Bench<Gtm>, high: u64, low: u64) {
    b.input("P02.0", true);
    b.run(high * NS);
    b.input("P02.0", false);
    b.run(low * NS);
}

#[test]
fn pwm_measurement_gives_period_and_pulse() {
    let mut b = bench();
    b.write(ch(0, CTRL), DSL | OWN);
    b.write(ch(0, IRQ_MODE), 2);
    b.write(ch(0, IRQ_EN), 1);
    connect(&mut b);
    b.write(ch(0, CTRL), DSL | OWN | EN);
    let start = b.now;
    pulse(&mut b, 300, 700);
    assert_eq!(b.read(ch(0, NOTIFY)), 0);
    pulse(&mut b, 400, 800);
    // The first period ends with the second rising edge: 1000 ns with 300 ns high.
    assert_eq!(b.services("TIM0SR0"), [start + 1_000 * NS]);
    assert_eq!(b.read(ch(0, GPR0)) & 0xFF_FFFF, 30);
    assert_eq!(b.read(ch(0, GPR1)) & 0xFF_FFFF, 100);
    // Both have the count of the third edge, so the data belongs together.
    assert_eq!(b.read(ch(0, GPR0)) >> 24, 3);
    assert_eq!(b.read(ch(0, GPR1)) >> 24, 3);
    b.input("P02.0", true);
    assert_eq!(b.read(ch(0, GPR0)) & 0xFF_FFFF, 40);
    assert_eq!(b.read(ch(0, GPR1)) & 0xFF_FFFF, 120);
    // NEWVAL was not cleared before the second capture: GPROFL.
    assert_eq!(b.read(ch(0, NOTIFY)), 0b1001);
    b.write(ch(0, NOTIFY), 0xFF);
    assert_eq!(b.read(ch(0, NOTIFY)), 0);
    b.run(50 * NS);
    assert_eq!(b.read(ch(0, CNT)), 5);
}

#[test]
fn input_events_capture_the_time_base() {
    let mut b = bench();
    connect(&mut b);
    b.write(0x100, 2);
    let base = b.now;
    // TIEM on both edges, GPR0 from TS0.
    b.write(ch(0, CTRL), 2 << 1 | ISL | EN);
    b.run(500 * NS);
    b.input("P02.0", true);
    assert_eq!(b.read(ch(0, GPR0)), 1 << 24 | 50);
    b.run(250 * NS);
    b.input("P02.0", false);
    assert_eq!(b.read(ch(0, GPR0)), 2 << 24 | 75);
    assert_eq!(b.read(ch(0, CNT)), 2);
    assert_eq!(b.now, base + 750 * NS);
}

#[test]
fn the_prescaler_captures_every_nth_edge() {
    let mut b = bench();
    connect(&mut b);
    b.write(ch(0, CNTS), 2);
    b.write(ch(0, IRQ_MODE), 2);
    b.write(ch(0, IRQ_EN), 1);
    b.write(ch(0, CTRL), 3 << 1 | DSL | EN);
    let start = b.now;
    for _ in 0..7 {
        pulse(&mut b, 50, 50);
    }
    // The third and the sixth rising edge.
    assert_eq!(b.services("TIM0SR0"), [start + 200 * NS, start + 500 * NS]);
}

#[test]
fn pulse_integration_adds_the_high_times() {
    let mut b = bench();
    connect(&mut b);
    b.write(ch(0, CTRL), 1 << 1 | DSL | OWN | EN);
    pulse(&mut b, 200, 1_000);
    pulse(&mut b, 300, 1_000);
    assert_eq!(b.read(ch(0, GPR0)) & 0xFF_FFFF, 50);
}

#[test]
fn one_shot_stops_after_the_first_period() {
    let mut b = bench();
    connect(&mut b);
    b.write(ch(0, CTRL), DSL | OWN | 1 << 4 | EN);
    pulse(&mut b, 300, 700);
    pulse(&mut b, 100, 100);
    pulse(&mut b, 100, 100);
    assert_eq!(b.read(ch(0, CTRL)) & 1, 0);
    assert_eq!(b.read(ch(0, GPR1)) & 0xFF_FFFF, 100);
}

#[test]
fn the_deglitch_filter_drops_short_pulses_and_delays_edges() {
    let mut b = bench();
    connect(&mut b);
    b.write(ch(0, IRQ_MODE), 2);
    b.write(ch(0, IRQ_EN), 1);
    b.write(ch(0, FLT_RE), 9);
    b.write(ch(0, FLT_FE), 9);
    // Individual deglitch time, up and down counter. Events on rising edges.
    b.write(ch(0, CTRL), 2 << 1 | DSL | FLT_EN | 1 << 20 | 1 << 22 | EN);
    pulse(&mut b, 50, 500);
    assert_eq!(b.services("TIM0SR0"), []);
    assert_eq!(b.read(ch(0, NOTIFY)), 1 << 5);
    let start = b.now;
    pulse(&mut b, 300, 500);
    // 10 counts of 10 ns.
    assert_eq!(b.services("TIM0SR0"), [start + 100 * NS]);
    assert_eq!(b.read(ch(0, ECNT)), 2);
}

#[test]
fn the_immediate_filter_passes_the_edge_and_ignores_bounces() {
    let mut b = bench();
    connect(&mut b);
    b.write(ch(0, IRQ_MODE), 2);
    b.write(ch(0, IRQ_EN), 1);
    b.write(ch(0, FLT_RE), 9);
    b.write(ch(0, CTRL), 2 << 1 | DSL | FLT_EN | EN);
    let start = b.now;
    pulse(&mut b, 20, 20);
    pulse(&mut b, 20, 200);
    assert_eq!(b.services("TIM0SR0"), [start]);
    // The low level is accepted when the filter time of 100 ns is over.
    assert_eq!(b.read(ch(0, ECNT)), 2);
}

#[test]
fn a_missing_edge_gives_a_timeout() {
    let mut b = bench();
    connect(&mut b);
    b.write(ch(0, IRQ_MODE), 2);
    b.write(ch(0, IRQ_EN), 1 << 4);
    b.write(ch(0, TDUV), 99);
    b.write(ch(0, CTRL), DSL | OWN | 1 << 30 | EN);
    let start = b.now;
    for _ in 0..3 {
        pulse(&mut b, 300, 400);
    }
    b.run(5_000 * NS);
    // The last rising edge was at 1400 ns. The timeout is 1000 ns.
    assert_eq!(b.services("TIM0SR0"), [start + 2_400 * NS]);
}

#[test]
fn a_long_period_sets_the_overflow_flag() {
    let mut b = bench();
    connect(&mut b);
    b.write(ch(0, CTRL), DSL | OWN | EN);
    b.input("P02.0", true);
    b.run((1 << 24) * 10 * NS - NS);
    assert_eq!(b.read(ch(0, NOTIFY)), 0);
    b.run(NS);
    assert_eq!(b.read(ch(0, NOTIFY)), 1 << 2);
}

#[test]
fn a_neighbor_input_and_a_constant_can_feed_a_channel() {
    let mut b = bench();
    connect(&mut b);
    // Channel 1 takes TIM_IN(0).
    b.write(ch(1, CTRL), 2 << 1 | DSL | 1 << 6 | EN);
    b.input("P02.0", true);
    assert_eq!(b.read(ch(1, ECNT)), 1);
    assert_eq!(b.read(0x1074), 3 | 3 << 8 | 1 << 16);
    // Channel 0 from VAL_0 = 0.
    b.write(IN_SRC, 2 << 2 | 1);
    assert_eq!(b.read(0x1074), 2 | 2 << 8 | 1 << 16);
    assert_eq!(b.read(IN_SRC), 3 << 2);
}

#[test]
fn a_tim_measures_a_tom_over_the_auxiliary_input() {
    let mut b = bench();
    b.write(0x300, 2 | 2 << 22);
    // TOM0 channel 2: 100 counts with 30 active.
    b.write(0x8000 + 0x80, 1 << 11);
    b.write(0x8000 + 0x80 + 0x0C, 100);
    b.write(0x8000 + 0x80 + 0x10, 30);
    b.write(0x8000 + 0x7C, 2 << 4);
    b.write(0x8000 + 0x74, 2 << 4);
    b.write(IN_SRC, (1 << 2 | 2) << 8);
    b.write(ch(2, CTRL), DSL | OWN | EN);
    b.run(5_000 * NS);
    assert_eq!(b.read(ch(2, GPR0)) & 0xFF_FFFF, 30);
    assert_eq!(b.read(ch(2, GPR1)) & 0xFF_FFFF, 100);
}

#[test]
fn level_interrupts_show_in_the_concentrator() {
    let mut b = bench();
    connect(&mut b);
    b.write(ch(0, IRQ_EN), 1);
    b.write(ch(0, CTRL), 2 << 1 | DSL | EN);
    pulse(&mut b, 50, 50);
    pulse(&mut b, 50, 50);
    assert_eq!(b.services("TIM0SR0").len(), 1);
    assert_eq!(b.read(0x608), 1);
    b.write(ch(0, NOTIFY), 1);
    assert_eq!(b.read(0x608), 0);
}

#[test]
fn state_and_limits() {
    let mut b = bench();
    connect(&mut b);
    b.write(ch(0, CTRL), DSL | OWN | EN);
    b.input("P02.0", true);
    b.run(150 * NS);
    let image = b.model.save();
    b.model = Gtm::new(GtmDevice::Tc37x);
    b.model.load(&image).expect("own image");
    b.run(150 * NS);
    b.input("P02.0", false);
    assert_eq!(b.read(ch(0, CNTS)) & 0xFF_FFFF, 30);
    let kind = b.refused(ch(0, CTRL), 5 << 1 | EN);
    assert!(matches!(kind, BusErrorKind::Unsupported { .. }));
}
