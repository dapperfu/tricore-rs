//! Register sequences of the iLLD GPT12 code examples with times calculated by hand. fGPT is
//! 100 MHz: one clock is 10 ns. The prescalers start with the module clock at time 0.
mod common;
use common::{Bench, NS};
use periph_timer::Gpt12;
use sim_periph::{Clock, Effect, Peripheral};
use tricore_memory::BusErrorKind;

const CLC: u32 = 0x00;
const PISEL: u32 = 0x04;
const T2CON: u32 = 0x10;
const T3CON: u32 = 0x14;
const T4CON: u32 = 0x18;
const T5CON: u32 = 0x1C;
const T6CON: u32 = 0x20;
const CAPREL: u32 = 0x30;
const T2: u32 = 0x34;
const T3: u32 = 0x38;
const T4: u32 = 0x3C;
const T5: u32 = 0x40;
const T6: u32 = 0x44;

const RUN: u32 = 1 << 6;
const DOWN: u32 = 1 << 7;
const UDE: u32 = 1 << 8;
const OE: u32 = 1 << 9;
const COUNTER: u32 = 1 << 3;
const RELOAD: u32 = 4 << 3;
const CAPTURE: u32 = 5 << 3;
const ROTATION: u32 = 6 << 3;
const EDGE_DETECT: u32 = 7 << 3;
/// fGPT / 4 for GPT1, fGPT / 2 for GPT2.
const FAST: u32 = 1 << 11;

fn bench() -> Bench<Gpt12> {
    let mut b = Bench::new(Gpt12::new(), Clock::Spb, 100_000_000);
    b.write(CLC, 0);
    b
}

/// GPT12_Timer_Interrupt_1: T3 counts down and reloads from T2 at each underflow.
#[test]
fn periodic_interrupt_with_reload() {
    let mut b = bench();
    b.write(T3CON, DOWN | 2 | FAST);
    b.write(T3, 99);
    b.write(T2CON, RELOAD | 7);
    b.write(T2, 99);
    b.modify(T3CON, RUN, RUN);
    b.events = 0;
    b.run(50_000 * NS);
    // 100 counts of 16 clocks are 16 us.
    let expected = [16_000, 32_000, 48_000].map(|t| t * NS);
    assert_eq!(b.services("T3"), expected);
    assert_eq!(b.services("T2"), expected);
    assert_eq!(b.events, 3);
    assert_eq!(b.read(T3), 99 - 12);
}

/// GPT12_PWM_Generation_1: T2 and T4 reload the low and the high time alternately.
#[test]
fn pwm_with_two_reload_timers() {
    let mut b = bench();
    b.write(T3CON, DOWN | FAST | OE);
    b.write(T3, 24);
    b.write(T2CON, RELOAD | 6);
    b.write(T2, 24);
    b.write(T4CON, RELOAD | 5);
    b.write(T4, 74);
    b.modify(T3CON, RUN, RUN);
    b.run(9_500 * NS);
    // 25 counts low and 75 counts high, 40 ns each.
    let expected = [
        (1_000, true),
        (4_000, false),
        (5_000, true),
        (8_000, false),
        (9_000, true),
    ]
    .map(|(t, level)| (t * NS, level));
    assert_eq!(b.edges("T3OUT", 0), expected);
}

/// GPT12_PWM_Capture_1: T2 captures the free-running T3 at each rising edge of T2INA.
#[test]
fn capture_of_a_period() {
    let mut b = bench();
    b.write(T3CON, FAST | RUN);
    b.write(T2CON, CAPTURE | 1);
    b.run(1_000 * NS);
    b.input("T2INA", true);
    let first = b.read(T2);
    b.run(1_000 * NS);
    b.input("T2INA", false);
    b.run(3_000 * NS);
    b.input("T2INA", true);
    assert_eq!((first, b.read(T2)), (25, 125));
    assert_eq!(b.services("T2"), [1_000 * NS, 5_000 * NS]);
}

/// GPT12_Timer_Concatenation_1: T5 counts both edges of T6OTL and runs with T6.
#[test]
fn concatenated_timers() {
    let mut b = bench();
    b.write(T6CON, FAST);
    b.write(T5CON, COUNTER | 7 | 1 << 9);
    b.write(T5, 0xFFFE);
    b.modify(T6CON, RUN, RUN);
    b.log.clear();
    let period = 65_536 * 20 * NS;
    b.run(2 * period + 1_000 * NS);
    assert_eq!(b.services("T6"), [period, 2 * period]);
    assert_eq!(b.services("T5"), [2 * period]);
    assert_eq!(b.read(T5), 0);
    assert_eq!(b.read(T6), 50);
    let high = |(_, e): &&(u64, Effect)| {
        *e == Effect::Trigger {
            source: 0,
            level: true,
        }
    };
    assert_eq!(b.log.iter().filter(high).count(), 2);
}

/// One electrical period of an encoder with phase A before phase B.
fn forward(b: &mut Bench<Gpt12>, a: &str, c: &str) {
    for (name, level) in [(a, true), (c, true), (a, false), (c, false)] {
        b.input(name, level);
        b.run(1_000 * NS);
    }
}
fn backward(b: &mut Bench<Gpt12>, a: &str, c: &str) {
    forward(b, c, a);
}

/// `IfxGpt12_IncrEnc_init` with T3: fourfold resolution, zero signal on T4IN, speed with T5.
#[test]
fn incremental_encoder_on_t3() {
    let mut b = bench();
    b.write(T5CON, 3 | 1 << 10 | 1 << 12 | 1 << 14 | 1 << 15 | RUN);
    b.write(T3CON, ROTATION | 3 | UDE | RUN);
    b.write(T4CON, CAPTURE | 1 | 1 << 11);
    for _ in 0..3 {
        forward(&mut b, "T3INA", "T3EUDA");
    }
    assert_eq!(b.read(T3), 12);
    assert_eq!(b.read(T3CON) >> 13, 0b001);
    // T5 runs at 100 MHz / 4 / 8. T3IN changes each 2 us: 6.25 counts.
    assert!((6..=7).contains(&b.read(CAPREL)));
    assert_eq!(b.services("CIRQ").len(), 6);
    backward(&mut b, "T3INA", "T3EUDA");
    assert_eq!(b.read(T3), 8);
    assert_eq!(b.read(T3CON) >> 13, 0b111);
    assert_eq!(b.services("T3").len(), 1);
    b.input("T4INA", true);
    assert_eq!((b.read(T4), b.services("T4").len()), (8, 1));
    b.input("T4INA", false);
    assert_eq!(b.read(T3), 0);
}

/// The same with T2: twofold resolution, reversed, and interrupts off.
#[test]
fn incremental_encoder_on_t2() {
    let mut b = bench();
    b.write(T2CON, EDGE_DETECT | 1 | UDE | DOWN | RUN | 1 << 12);
    b.write(T2, 100);
    for _ in 0..3 {
        forward(&mut b, "T2INA", "T2EUDA");
    }
    assert_eq!(b.read(T2), 94);
    assert_eq!(b.services("T2"), []);
}

#[test]
fn counter_and_gated_modes() {
    let mut b = bench();
    b.write(T3CON, COUNTER | 3 | UDE | RUN);
    b.input("T3INA", true);
    b.input("T3INA", false);
    b.input("T3EUDA", true);
    b.input("T3INA", true);
    assert_eq!(b.read(T3), 1);
    // T6 counts while T6INB is high.
    b.write(PISEL, 1 << 12);
    b.write(T6CON, 3 << 3 | FAST | RUN);
    b.run(1_000 * NS);
    assert_eq!(b.read(T6), 0);
    b.input("T6INB", true);
    b.run(1_000 * NS);
    b.input("T6INB", false);
    b.run(1_000 * NS);
    assert_eq!(b.read(T6), 50);
}

#[test]
fn caprel_multiplies_a_frequency() {
    let mut b = bench();
    b.write(T6CON, FAST | DOWN | 1 << 15 | OE);
    b.write(CAPREL, 49);
    b.write(T6, 49);
    b.modify(T6CON, RUN, RUN);
    b.run(3_500 * NS);
    let expected = [(1_000, true), (2_000, false), (3_000, true)].map(|(t, l)| (t * NS, l));
    assert_eq!(b.edges("T6OUT", 0), expected);
    // CAPIN captures T5 and clears it.
    b.write(T5CON, RUN | 1 << 12 | 1 << 14 | 1 << 15);
    b.run(1_000 * NS);
    b.input("CAPINA", true);
    assert_eq!((b.read(CAPREL), b.read(T5)), (50, 0));
    assert_eq!(b.services("CIRQ").len(), 1);
}

#[test]
fn the_state_survives_a_round_trip() {
    let setup = || {
        let mut b = bench();
        b.write(T3CON, FAST | DOWN | OE | RUN);
        b.write(T2CON, RELOAD | 7);
        b.write(T2, 17);
        b.run(700 * NS);
        b
    };
    let (mut a, mut b) = (setup(), setup());
    let image = a.model.save();
    b.model = Gpt12::new();
    b.model.load(&image).expect("own image");
    a.run(10_000 * NS);
    b.run(10_000 * NS);
    assert_eq!(a.edges("T3OUT", 0), b.edges("T3OUT", 0));
    assert_eq!(a.model.save(), b.model.save());
}

#[test]
fn names_and_limits() {
    let mut b = bench();
    for name in ["T2INA", "T3INC", "T6EUDB", "CAPINB", "T3OUT", "T6OUT"] {
        assert!(b.model.port(name).is_some(), "{name}");
    }
    assert_eq!(b.model.port("T2INC"), None);
    assert_eq!(b.model.irq_line("T7"), None);
    let kind = b.refused(T3CON, RELOAD);
    assert!(matches!(kind, BusErrorKind::Unsupported { .. }));
    assert_eq!(b.refused(0x24, 0), BusErrorKind::Denied);
}
