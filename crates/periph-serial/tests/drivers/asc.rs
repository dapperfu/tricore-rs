//! Driver `IfxAsclin_Asc` and the polling loop of the `printf` examples.
//!
//! fA is 200 MHz, PRESCALER 1, NUMERATOR 1, DENOMINATOR 217 and OVERSAMPLING 3. One tick takes
//! 2170 ns / 1 and one bit 4 ticks = 8680 ns, 115207 Bd.

use crate::bench::Bench;
use periph_serial::wire::UartDecoder;
use periph_serial::{Asclin, CharacterFormat};
use sim_kernel::{Rate, SimTime};
use sim_periph::{Clock, Requester, ResetKind};
use tricore_memory::{BusErrorKind, Width};

const BIT: u64 = 8680;
const IOCR: u32 = 0x04;
const TXFIFOCON: u32 = 0x0C;
const RXFIFOCON: u32 = 0x10;
const BITCON: u32 = 0x14;
const FRAMECON: u32 = 0x18;
const DATCON: u32 = 0x1C;
const BRG: u32 = 0x20;
const FLAGS: u32 = 0x34;
const FLAGSSET: u32 = 0x38;
const FLAGSCLEAR: u32 = 0x3C;
const FLAGSENABLE: u32 = 0x40;
const TXDATA: u32 = 0x44;
const RXDATA: u32 = 0x48;
const CSR: u32 = 0x4C;
const ONE_STOP: u32 = 1 << 9;
const LOOPBACK: u32 = 1 << 28;
const RFL: u32 = 1 << 28;
const TFL: u32 = 1 << 31;

/// `IfxAsclin_Asc_initModule` with its default configuration.
fn init(b: &mut Bench, a: usize, iocr: u32, framecon: u32, datlen: u32) {
    b.w(a, 0x00, 0);
    assert_eq!(b.r(a, 0x00) & 2, 0);
    b.w(a, CSR, 0);
    assert_eq!(b.r(a, CSR) >> 31, 0);
    b.w(a, BITCON, 1);
    b.w(a, CSR, 2);
    assert_eq!(b.r(a, CSR) >> 31, 1);
    b.w(a, BRG, 1 << 16 | 217);
    b.set_bits(a, BITCON, 0x0F0F_0000, 3 << 24 | 3 << 16);
    b.w(a, CSR, 0);
    b.w(a, IOCR, iocr);
    b.w(a, FRAMECON, framecon);
    b.w(a, DATCON, datlen - 1);
    b.w(a, TXFIFOCON, 1 << 6);
    b.w(a, RXFIFOCON, 1 << 6);
    b.set_bits(a, FRAMECON, 3 << 16, 1 << 16);
    b.w(a, CSR, 2);
    b.w(a, FLAGSCLEAR, u32::MAX);
    b.set_bits(a, RXFIFOCON, 2, 2);
    b.set_bits(a, TXFIFOCON, 2, 2);
    b.set_bits(a, TXFIFOCON, 1, 1);
    b.set_bits(a, RXFIFOCON, 1, 1);
}

fn clocks() -> [(Clock, u64); 1] {
    [(Clock::AsclinFast, 200_000_000)]
}

fn looped(framecon: u32, datlen: u32) -> (Bench, usize) {
    let mut b = Bench::default();
    let a = b.add(Asclin::new(), &clocks());
    b.wire(&[(a, "TX")], &[(a, "RXC")]);
    init(&mut b, a, 2, framecon, datlen);
    (b, a)
}

/// 0x41 goes out as 0 1000 0010 1: level changes after 0, 1, 2, 7, 8 and 9 bits.
#[test]
fn a_character_appears_on_the_pin_and_returns() {
    let (mut b, a) = looped(ONE_STOP, 8);
    b.w(a, FLAGSENABLE, RFL | TFL | 1 << 17);
    b.run_for(1000);
    let t = b.now;
    b.w(a, TXDATA, 0x41);
    b.run_for(20 * BIT);
    let bits = [
        (0, false),
        (1, true),
        (2, false),
        (7, true),
        (8, false),
        (9, true),
    ];
    assert_eq!(b.edges(a, "TX", t), bits.map(|(n, l)| (n * BIT, l)));
    // The byte leaves the FIFO at once. The stop bit is sampled at tick 3 of bit 9.
    assert_eq!(b.services(a, "TX", t), [0]);
    assert_eq!(b.services(a, "RX", t), [9 * BIT + 3 * BIT / 4]);
    assert_eq!(b.services(a, "ERR", t), [10 * BIT]);
    assert_eq!(b.r(a, RXFIFOCON) >> 16 & 0x1F, 1);
    assert_eq!(b.r(a, RXDATA), 0x41);
    assert_eq!(b.r(a, RXFIFOCON) >> 16 & 0x1F, 0);
    assert!(b.unsupported.is_empty());
}

#[test]
fn polling_output_of_the_printf_examples() {
    let (mut b, a) = looped(ONE_STOP, 8);
    b.w(a, FLAGSSET, TFL);
    let (text, t) = (b"Hello TriCore\n", b.now);
    let mut got = vec![];
    for c in text {
        b.wait(a, FLAGS, TFL);
        b.w(a, FLAGSCLEAR, TFL);
        b.w(a, TXDATA, u32::from(*c));
        while b.r(a, RXFIFOCON) >> 16 & 0x1F > 0 {
            got.push(b.r(a, RXDATA) as u8);
        }
    }
    while got.len() < text.len() {
        b.wait(a, FLAGS, RFL);
        b.w(a, FLAGSCLEAR, RFL);
        while b.r(a, RXFIFOCON) >> 16 & 0x1F > 0 {
            got.push(b.r(a, RXDATA) as u8);
        }
    }
    assert_eq!(got, text);
    // The frames follow each other without a gap.
    let last = b.edges(a, "TX", t).last().unwrap().0;
    assert_eq!(last, (10 * (text.len() as u64 - 1) + 9) * BIT);
    // An independent decoder reads the same text from the pin.
    let mut d = UartDecoder::new(Rate::hz(115_200).unwrap(), CharacterFormat::EIGHT_N_ONE);
    let mut seen = vec![];
    for (ns, level) in b.edges(a, "TX", t) {
        seen.extend(d.edge(SimTime(ns * 1000), level));
    }
    seen.extend(d.deadline().and_then(|at| d.poll(at)));
    assert_eq!(seen.iter().map(|c| c.data as u8).collect::<Vec<_>>(), text);
}

/// One event per level change, one per received and one per sent frame.
#[test]
fn bits_without_a_change_cost_no_event() {
    let (mut b, a) = looped(ONE_STOP, 8);
    b.events = 0;
    b.w(a, TXDATA, 0xFF);
    b.run_for(20 * BIT);
    // The start bit begins within the write.
    assert!(b.events <= 3, "{} events", b.events);
    assert_eq!(b.r(a, RXDATA), 0xFF);
}

/// Seven bits, MSB first, odd parity, two stop bits. 0x03: 0 0000011 1 11.
#[test]
fn format_with_parity_and_two_stop_bits() {
    let framecon = 2 << 9 | 1 << 28 | 1 << 30 | 1 << 31;
    let (mut b, a) = looped(framecon, 7);
    b.run_for(1000);
    let t = b.now;
    b.w(a, TXDATA, 0x03);
    b.w(a, TXDATA, 0x40);
    b.run_for(30 * BIT);
    // The second one starts after 11 bits: 0 1000000 0 11.
    let bits = [
        (0, false),
        (6, true),
        (11, false),
        (12, true),
        (13, false),
        (20, true),
    ];
    assert_eq!(b.edges(a, "TX", t), bits.map(|(n, l)| (n * BIT, l)));
    assert_eq!((b.r(a, RXDATA), b.r(a, RXDATA)), (0x03, 0x40));
    assert_eq!(b.r(a, FLAGS) & 0x0F05_0000, 0);
}

#[test]
fn nine_bits_take_two_fifo_bytes() {
    let (mut b, a) = looped(ONE_STOP, 9);
    b.set_bits(a, TXFIFOCON, 3 << 6, 2 << 6);
    b.set_bits(a, RXFIFOCON, 3 << 6, 2 << 6);
    b.w(a, TXDATA, 0x1A5);
    b.run_for(20 * BIT);
    assert_eq!(b.r(a, RXFIFOCON) >> 16 & 0x1F, 2);
    assert_eq!(b.r(a, RXDATA), 0x1A5);
}

#[test]
fn receive_errors_set_their_flags() {
    let mut b = Bench::default();
    let a = b.add(Asclin::new(), &clocks());
    b.set(a, "RXA", true);
    init(&mut b, a, 0, ONE_STOP | 1 << 30, 8);
    b.w(a, FLAGSENABLE, 1 << 16 | 1 << 18 | 1 << 26);
    // A long low level: even parity of zero is right, the stop bit is missing.
    b.set(a, "RXA", false);
    b.run_for(12 * BIT);
    assert_eq!(b.r(a, FLAGS) >> 16 & 0x405, 4);
    b.set(a, "RXA", true);
    b.run_for(BIT);
    b.w(a, FLAGSCLEAR, u32::MAX);
    // Only the first data bit is high, and the parity bit is low.
    for level in [false, true, false] {
        b.set(a, "RXA", level);
        b.run_for(BIT);
    }
    b.run_for(7 * BIT);
    b.set(a, "RXA", true);
    b.run_for(2 * BIT);
    assert_eq!(b.r(a, FLAGS) >> 16 & 0x405, 1);
    // 17 bytes into 16 places.
    b.w(a, FLAGSCLEAR, u32::MAX);
    b.set_bits(a, RXFIFOCON, 1, 1);
    for n in 0..17 {
        assert_eq!(b.r(a, FLAGS) >> 26 & 1, 0, "byte {n}");
        b.set(a, "RXA", false);
        b.run_for(10 * BIT);
        b.set(a, "RXA", true);
        b.run_for(2 * BIT);
    }
    assert_eq!(b.r(a, FLAGS) >> 26 & 1, 1);
    assert_eq!(b.r(a, RXFIFOCON) >> 16 & 0x1F, 16);
    // Reading an empty FIFO and filling a full one.
    b.set_bits(a, RXFIFOCON, 1, 1);
    b.r(a, RXDATA);
    assert_eq!(b.r(a, FLAGS) >> 27 & 1, 1);
    b.set_bits(a, TXFIFOCON, 2, 0);
    (0..17).for_each(|_| b.w(a, TXDATA, 0));
    assert_eq!(b.r(a, FLAGS) >> 30 & 1, 1);
}

/// The transmit handler refills at a level of 4, the receive handler drains above 8.
#[test]
fn interrupts_at_fifo_levels() {
    let (mut b, a) = looped(ONE_STOP, 8);
    b.set_bits(a, TXFIFOCON, 0xF30, 4 << 8 | 2 << 4);
    b.set_bits(a, RXFIFOCON, 0xF30, 7 << 8 | 2 << 4);
    b.w(a, FLAGSENABLE, RFL | TFL);
    b.set_bits(a, TXFIFOCON, 2, 0);
    (0..16).for_each(|n| b.w(a, TXDATA, n));
    b.run_for(1000);
    let t = b.now;
    b.set_bits(a, TXFIFOCON, 2, 2);
    b.run_for(200 * BIT);
    // The 12th byte leaves 4. It starts after 11 frames.
    assert_eq!(b.services(a, "TX", t), [110 * BIT]);
    // The eighth byte arrives: level 8, one above INTLEVEL.
    assert_eq!(b.services(a, "RX", t), [79 * BIT + 3 * BIT / 4]);
    assert_eq!(
        (0..16).map(|_| b.r(a, RXDATA)).collect::<Vec<_>>(),
        (0..16).collect::<Vec<_>>()
    );
}

#[test]
fn internal_loopback_ignores_the_pin() {
    let mut b = Bench::default();
    let a = b.add(Asclin::new(), &clocks());
    b.set(a, "RXA", false);
    init(&mut b, a, LOOPBACK, ONE_STOP, 8);
    b.w(a, TXDATA, 0x5A);
    b.run_for(12 * BIT);
    assert_eq!(b.r(a, RXDATA), 0x5A);
}

#[test]
fn clear_to_send_holds_the_next_character() {
    let (mut b, a) = looped(ONE_STOP, 8);
    b.set(a, "CTSB", false);
    b.set_bits(a, IOCR, 3 << 16 | 1 << 29, 1 << 16 | 1 << 29);
    b.run_for(1000);
    let t = b.now;
    b.w(a, TXDATA, 0x55);
    b.run_for(5 * BIT);
    assert_eq!(b.edges(a, "TX", t), []);
    b.set(a, "CTSB", true);
    b.run_for(12 * BIT);
    assert_eq!(b.edges(a, "TX", t)[0], (5 * BIT, false));
    assert_eq!(b.r(a, RXDATA), 0x55);
}

/// A pulse of 100 ns passes without the filter and not with 15 clocks of 10 ns.
#[test]
fn glitch_filter() {
    for (depth, falling_edge) in [(0, 1), (15, 0)] {
        let mut b = Bench::default();
        let a = b.add(Asclin::new(), &clocks());
        init(&mut b, a, depth << 4, ONE_STOP, 8);
        b.set(a, "RXA", false);
        b.run_for(100);
        b.set(a, "RXA", true);
        b.run_for(20 * BIT);
        assert_eq!(b.r(a, FLAGS) >> 5 & 1, falling_edge);
        assert_eq!(b.r(a, RXFIFOCON) >> 16 & 0x1F, 0);
    }
}

#[test]
fn module_reset_and_protection() {
    let (mut b, a) = looped(ONE_STOP, 8);
    let closed = Requester {
        endinit_open: false,
        ..Requester::OPEN
    };
    let result = b.call_as(a, closed, |p, ctx| p.write(0xF4, Width::Word, 1, ctx));
    assert_eq!(result.unwrap_err().kind, BusErrorKind::Denied);
    // ACCEN0 without CPU0.
    b.w(a, 0xFC, !1);
    assert!(b.try_write(a, TXDATA, 0).is_err());
    b.w(a, 0xFC, !0);
    b.w(a, TXDATA, 0);
    b.w(a, 0xF4, 1);
    b.w(a, 0xF0, 1);
    assert_eq!(b.r(a, 0xF4), 2);
    b.w(a, 0xEC, 1);
    assert_eq!(b.r(a, 0xF4), 0);
    assert_eq!((b.r(a, FRAMECON), b.r(a, CSR), b.r(a, FLAGS)), (0, 0, 0));
    assert!(b.edges(a, "TX", SimTime::ZERO).last().unwrap().1);
    b.call(a, |p, ctx| p.reset(ResetKind::Application, ctx));
    assert_eq!(b.r(a, 0x00), 3);
    assert!(b.try_write(a, TXDATA, 0).is_err());
}

#[test]
fn what_is_not_modeled_says_so() {
    let (mut b, a) = looped(ONE_STOP, 8);
    for (offset, value) in [
        (CSR, 1),
        (RXFIFOCON, 1 << 31),
        (0x28, 1 << 27),
        (TXFIFOCON, 3 << 4),
    ] {
        let kind = b.try_write(a, offset, value).unwrap_err().kind;
        assert!(
            matches!(kind, BusErrorKind::Unsupported { .. }),
            "{offset:#x}"
        );
    }
    b.w(a, BITCON, 1);
    b.w(a, TXDATA, 0);
    assert_eq!(b.unsupported.len(), 1);
}

/// 0xA5 goes out as 0 1010 0101 1, with the last change after 8 bits. A state taken within a frame continues with the same waveform.
#[test]
fn state_survives_a_round_trip() {
    let (mut b, a) = looped(ONE_STOP, 8);
    b.run_for(1000);
    let t = b.now;
    b.w(a, TXDATA, 0xA5);
    b.run_for(3 * BIT);
    let state = b.parts[a].save();
    let mut copy = Asclin::new();
    sim_periph::Peripheral::load(&mut copy, &state).unwrap();
    assert_eq!(sim_periph::Peripheral::save(&copy), state);
    b.parts[a] = Box::new(copy);
    b.run_for(12 * BIT);
    assert_eq!(b.r(a, RXDATA), 0xA5);
    assert_eq!(b.edges(a, "TX", t).last().unwrap(), &(8 * BIT, true));
    assert!(sim_periph::Peripheral::load(&mut Asclin::new(), &[1, 2]).is_err());
}

/// The clock halves in the middle of a frame: the rest of it takes twice as long.
#[test]
fn a_clock_change_stretches_the_frame() {
    let (mut b, a) = looped(ONE_STOP, 8);
    b.run_for(1000);
    let t = b.now;
    b.w(a, TXDATA, 0);
    b.run_for(4 * BIT);
    b.call(a, |p, ctx| {
        p.clock_changed(Clock::AsclinFast, Rate::hz(100_000_000), ctx)
    });
    b.run_for(20 * BIT);
    assert_eq!(
        b.edges(a, "TX", t),
        [(0, false), (4 * BIT + 5 * 2 * BIT, true)]
    );
    assert_eq!(b.r(a, RXFIFOCON) >> 16 & 0x1F, 1);
}
