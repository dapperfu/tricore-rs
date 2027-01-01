//! Driver `IfxAsclin_Lin`: a master and a slave on one bus.
//!
//! fA is 200 MHz, PRESCALER 3, NUMERATOR/DENOMINATOR 1/156 and OVERSAMPLING 15: a tick of
//! 3120 ns and a bit of 49920 ns, 20032 Bd.

use crate::bench::Bench;
use periph_serial::Asclin;
use sim_periph::Clock;

const BIT: u64 = 49_920;
const TH: u32 = 1;
const TR: u32 = 1 << 1;
const RH: u32 = 1 << 2;
const RR: u32 = 1 << 3;
const ERRORS: u32 = 1 << 18 | 1 << 19 | 1 << 20 | 1 << 22 | 1 << 24 | 1 << 25;
/// Identifier 0x12 with its parity bits: P0 = 0^1^0^1 = 0, P1 = !(1^0^1^0) = 1.
const ID: u32 = 0x92;

fn init(b: &mut Bench, a: usize, master: bool) {
    b.w(a, 0x00, 0);
    b.w(a, 0x14, 9 << 24 | 15 << 16 | 3 | 1 << 31);
    b.w(a, 0x20, 1 << 16 | 156);
    b.w(a, 0x04, 0);
    b.w(a, 0x18, 1 << 9 | 1 << 12 | 1 << 29 | 1 << 30);
    b.w(a, 0x28, 1 << 25 | u32::from(master) << 26);
    b.w(a, 0x2C, if master { 13 } else { 11 });
    b.w(a, 0x30, 56);
    b.w(a, 0x1C, 1 << 15 | 255 << 16);
    b.w(a, 0x0C, 1 << 6);
    b.w(a, 0x10, 1 << 6);
    b.set_bits(a, 0x18, 3 << 16, 3 << 16);
    b.w(a, 0x4C, 2);
    b.w(a, 0x40, 0x5FFF_000F & !(1 << 28));
}

fn bus() -> (Bench, usize, usize) {
    let mut b = Bench::default();
    let clocks = [(Clock::AsclinFast, 200_000_000)];
    let (m, s) = (b.add(Asclin::new(), &clocks), b.add(Asclin::new(), &clocks));
    b.wire(&[(m, "TX"), (s, "TX")], &[(m, "RXA"), (s, "RXA")]);
    init(&mut b, m, true);
    init(&mut b, s, false);
    (b, m, s)
}

fn prepare(b: &mut Bench, a: usize, receive: bool) {
    b.w(a, 0x3C, u32::MAX);
    b.set_bits(a, 0x10, 3, 1 | u32::from(receive) << 1);
    b.set_bits(a, 0x0C, 3, 1 | u32::from(!receive) << 1);
}

fn send_header(b: &mut Bench, m: usize, id: u32) {
    prepare(b, m, false);
    b.w(m, 0x44, id);
    b.w(m, 0x38, 1 << 14);
}

fn send_response(b: &mut Bench, a: usize, data: &[u32]) {
    b.set_bits(a, 0x1C, 0xF, data.len() as u32 - 1);
    prepare(b, a, false);
    data.iter().for_each(|d| b.w(a, 0x44, *d));
    b.w(a, 0x38, 1 << 15);
}

fn expect_response(b: &mut Bench, a: usize, len: u32) {
    b.set_bits(a, 0x1C, 0xF, len - 1);
    prepare(b, a, true);
}

fn read(b: &mut Bench, a: usize) -> Vec<u32> {
    let n = b.r(a, 0x10) >> 16 & 0x1F;
    (0..n).map(|_| b.r(a, 0x48)).collect()
}

/// Break 13, delimiter 1, sync 0 1010 1010 1, identifier 0 0100 1001 1.
#[test]
fn header_waveform() {
    let (mut b, m, s) = bus();
    prepare(&mut b, s, true);
    b.run_for(1000);
    let t = b.now;
    send_header(&mut b, m, ID);
    b.wait(m, 0x34, TH);
    assert_eq!((b.now.0 - t.0) / 1000, 34 * BIT);
    let sync = (0..10).map(|i| (14 + i, i % 2 == 1));
    let id = [
        (24, false),
        (26, true),
        (27, false),
        (29, true),
        (30, false),
        (32, true),
    ];
    let bits = [(0, false), (13, true)].into_iter().chain(sync).chain(id);
    let bits: Vec<_> = bits.map(|(n, l)| (n * BIT, l)).collect();
    assert_eq!(b.edges(m, "TX", t), bits);
    assert_ne!(b.r(s, 0x34) & RH, 0);
    assert_eq!(read(&mut b, s), [ID]);
    // The break is recognized after 11 bits.
    assert_eq!(b.services(s, "ERR", t), [11 * BIT]);
    assert_eq!((b.r(m, 0x34) | b.r(s, 0x34)) & ERRORS, 0);
}

/// Enhanced checksum of 0x92, 0x01 and 0xFF: 0x93, then 0x192 folds to 0x93. Inverted 0x6C.
#[test]
fn slave_answers_with_a_checksum() {
    let (mut b, m, s) = bus();
    b.set_bits(m, 0x28, 1 << 23, 1 << 23);
    prepare(&mut b, s, true);
    send_header(&mut b, m, ID);
    b.wait(m, 0x34, TH);
    expect_response(&mut b, m, 2);
    b.wait(s, 0x34, RH);
    let t = b.now;
    send_response(&mut b, s, &[0x01, 0xFF]);
    b.wait(s, 0x34, TR);
    assert_eq!((b.now.0 - t.0) / 1_000_000, 30 * BIT / 1000);
    b.wait(m, 0x34, RR);
    assert_eq!(read(&mut b, m), [0x01, 0xFF, 0x6C]);
    assert_eq!((b.r(m, 0x34) | b.r(s, 0x34)) & ERRORS, 0);
}

#[test]
fn master_sends_the_response() {
    let (mut b, m, s) = bus();
    prepare(&mut b, s, true);
    send_header(&mut b, m, ID);
    b.wait(m, 0x34, TH);
    assert_eq!(read(&mut b, s), [ID]);
    expect_response(&mut b, s, 8);
    let data = [1, 2, 3, 4, 5, 6, 7, 8];
    send_response(&mut b, m, &data);
    b.wait(s, 0x34, RR);
    assert_eq!(read(&mut b, s), data);
    b.wait(m, 0x34, TR);
    assert_eq!((b.r(m, 0x34) | b.r(s, 0x34)) & ERRORS, 0);
    // The next frame works as well.
    prepare(&mut b, s, true);
    send_header(&mut b, m, ID);
    b.wait(s, 0x34, RH);
    assert_eq!(read(&mut b, s), [ID]);
}

/// The slave uses the classic checksum, which leaves the identifier out.
#[test]
fn checksum_error() {
    let (mut b, m, s) = bus();
    b.set_bits(s, 0x1C, 1 << 15, 0);
    prepare(&mut b, s, true);
    send_header(&mut b, m, ID);
    b.wait(m, 0x34, TH);
    expect_response(&mut b, m, 1);
    send_response(&mut b, s, &[0x10]);
    b.wait(m, 0x34, RR);
    assert_ne!(b.r(m, 0x34) & 1 << 24, 0);
}

/// DATCON.RM selects the start: the break, or the end of the header.
#[test]
fn a_missing_response_times_out() {
    for (mode, limit, expected) in [(0, 60, 60), (1, 30, 64)] {
        let (mut b, m, s) = bus();
        b.set_bits(m, 0x1C, 0xFF << 16 | 1 << 14, limit << 16 | mode << 14);
        prepare(&mut b, s, true);
        b.run_for(1000);
        let t = b.now;
        send_header(&mut b, m, ID);
        b.wait(m, 0x34, TH);
        expect_response(&mut b, m, 2);
        b.wait(m, 0x34, 1 << 20);
        // The header ends where its stop bit is sampled, at most one bit early.
        let time = (b.now.0 - t.0) / 1000;
        assert!(
            time <= expected * BIT && time > (expected - 1) * BIT,
            "{time}"
        );
    }
}

#[test]
fn a_header_without_end_times_out() {
    let (mut b, _, s) = bus();
    b.wire(&[], &[]);
    prepare(&mut b, s, true);
    b.run_for(1000);
    let t = b.now;
    b.set(s, "RXA", false);
    b.run_for(13 * BIT);
    b.set(s, "RXA", true);
    b.wait(s, 0x34, 1 << 19);
    assert_eq!((b.now.0 - t.0) / 1000, 56 * BIT);
}

/// Somebody holds the bus low: the sent delimiter does not come back.
#[test]
fn a_held_bus_is_a_collision() {
    let (mut b, m, _) = bus();
    let t = b.now;
    send_header(&mut b, m, ID);
    b.run_for(5 * BIT);
    b.set(m, "RXA", true);
    b.wait(m, 0x34, 1 << 25);
    assert!((b.now.0 - t.0) / 1000 < 7 * BIT);
    b.run_for(40 * BIT);
    assert_eq!(b.r(m, 0x34) & TH, 0);
}
