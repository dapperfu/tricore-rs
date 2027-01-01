//! Drivers `IfxQspi_SpiMaster` and `IfxQspi_SpiSlave`.
//!
//! fQSPI is 200 MHz, a cycle of 5 ns. TQ 0, Q 4, A 1, B 1 and C 1 give quanta of 25 ns, a bit
//! of 4 quanta = 100 ns with the clock edge in the middle, and a sample 75 ns into the bit.
//! Each delay is 4^1 * (4 + 1) = 20 cycles = 100 ns.

use crate::bench::Bench;
use periph_serial::Qspi;
use periph_serial::wire::{SpiEndpoint, SpiFormat};
use sim_kernel::{Rate, SimTime};
use sim_periph::Clock;
use tricore_memory::{BusErrorKind, Width};

const PISEL: u32 = 0x04;
const GLOBALCON: u32 = 0x10;
const GLOBALCON1: u32 = 0x14;
const ECON1: u32 = 0x24;
const STATUS: u32 = 0x40;
const SSOC: u32 = 0x48;
const FLAGSCLEAR: u32 = 0x54;
const XXLCON: u32 = 0x58;
const MIXENTRY: u32 = 0x5C;
const BACONENTRY: u32 = 0x60;
const DATAENTRY: u32 = 0x64;
const RXEXIT: u32 = 0x90;

const LAST: u32 = 1;
const BYTES: u32 = 1 << 22;
/// Delays of 100 ns, MSB first, channel 1.
const BACON: u32 = 1 << 28 | 1 << 21 | DELAY << 1 | DELAY << 7 | DELAY << 13;
/// LEN 4 and PRE 1.
const DELAY: u32 = 4 << 3 | 1;
const ECON: u32 = 1 << 12 | 1 << 10 | 1 << 8 | 1 << 6 | 4;
const fn bits(n: u32) -> u32 {
    (n - 1) << 23
}

/// `IfxQspi_SpiMaster_initModule` and `initChannel` for channel 1, active low.
fn init_master(b: &mut Bench, q: usize, econ: u32, globalcon1: u32) {
    b.w(q, 0x00, 8);
    assert_eq!(b.r(q, 0x00) & 2, 0);
    b.w(q, GLOBALCON, 15 << 10 | 1 << 29 | 1 << 30);
    b.w(q, GLOBALCON1, globalcon1);
    b.w(q, PISEL, 0);
    b.w(q, FLAGSCLEAR, 0xFFFF);
    b.set_bits(q, GLOBALCON, 1 << 24, 1 << 24);
    b.w(q, ECON1, econ);
    b.w(q, SSOC, 1 << 17);
}

fn master(econ: u32, globalcon1: u32) -> (Bench, usize) {
    let mut b = Bench::default();
    let q = b.add(Qspi::new(), &[(Clock::Qspi, 200_000_000)]);
    b.wire(&[(q, "MTSR")], &[(q, "MRSTA")]);
    init_master(&mut b, q, econ, globalcon1);
    b.run_for(1000);
    (b, q)
}
fn rx_level(b: &mut Bench, q: usize) -> u32 {
    b.r(q, STATUS) >> 19 & 7
}

/// Idle 100 + 100, lead 100, eight bits, trail 100. 0xA5 = 1010 0101.
#[test]
fn a_byte_has_all_phases() {
    let (mut b, q) = master(ECON, 0);
    let t = b.now;
    b.w(q, BACONENTRY, BACON | LAST | bits(8));
    b.w(q, DATAENTRY, 0xA5);
    b.run_for(3000);
    assert_eq!(b.edges(q, "SLSO1", t), [(200, false), (1200, true)]);
    let clock: Vec<_> = (0..16).map(|i| (300 + 50 * i, i % 2 == 0)).collect();
    assert_eq!(b.edges(q, "SCLK", t), clock);
    let data = [
        (0, true),
        (1, false),
        (2, true),
        (3, false),
        (5, true),
        (6, false),
        (7, true),
    ];
    assert_eq!(b.edges(q, "MTSR", t), data.map(|(n, l)| (300 + 100 * n, l)));
    assert_eq!(rx_level(&mut b, q), 1);
    assert_eq!(b.r(q, RXEXIT), 0xA5);
    assert_eq!(b.r(q, STATUS) & 0x1FF, 0);
    assert!(b.unsupported.is_empty());
    assert_eq!(b.edges(q, "SLSO0", t), []);
}

/// CPH 0: data is valid before the first edge. CPOL 1: the clock idles high.
#[test]
fn clock_phase_and_polarity() {
    let (mut b, q) = master(ECON & !(1 << 12) | 1 << 13, 0);
    let t = b.now;
    b.w(q, BACONENTRY, BACON & !(1 << 21) | LAST | bits(4));
    b.w(q, DATAENTRY, 0b0001);
    b.run_for(3000);
    // The idle level changes between IDLEA and IDLEB.
    let clock = b.edges(q, "SCLK", t);
    assert_eq!(clock[..3], [(100, true), (350, false), (400, true)]);
    assert_eq!(clock.len(), 9);
    // LSB first.
    assert_eq!(b.edges(q, "MTSR", t), [(300, true), (400, false)]);
    assert_eq!(b.r(q, RXEXIT), 1);
}

/// Four words of one frame as the driver writes them: BACON, three words, BACON with LAST.
#[test]
fn short_continuous_frame_keeps_the_select() {
    let (mut b, q) = master(ECON, 1 << 9 | 1 << 10);
    let t = b.now;
    b.w(q, BACONENTRY, BACON | bits(8));
    for word in [1, 2, 3] {
        b.w(q, DATAENTRY, word);
    }
    assert!(b.r(q, STATUS) >> 16 & 7 < 4);
    b.run_for(1000);
    b.w(q, BACONENTRY, BACON | LAST | bits(8));
    b.w(q, DATAENTRY, 4);
    let mut got = vec![];
    while got.len() < 4 {
        b.wait(q, STATUS, 7 << 19);
        got.push(b.r(q, RXEXIT));
    }
    assert_eq!(got, [1, 2, 3, 4]);
    b.run_for(1000);
    // Each block: lead 100, data 800, trail 100.
    assert_eq!(b.edges(q, "SLSO1", t), [(200, false), (4200, true)]);
    let received = b.services(q, "RX", t);
    assert_eq!(received, [1100, 2100, 3100, 4100]);
}

/// Long mode over MIXENTRY: 17 bytes are a block of 16 and a block of one.
#[test]
fn long_mode_tells_configuration_from_data() {
    let (mut b, q) = master(ECON, 0);
    let t = b.now;
    let words = [0x0403_0201, 0x0807_0605, 0x0C0B_0A09, 0x100F_0E0D];
    b.w(q, BACONENTRY, BACON | BYTES | bits(16));
    let mixed = words
        .into_iter()
        .chain([BACON | BYTES | LAST | bits(1), 0x11]);
    let mut got = vec![];
    for word in mixed {
        while b.r(q, STATUS) >> 16 & 7 == 4 {
            b.run_for(50);
        }
        b.w(q, MIXENTRY, word);
        while rx_level(&mut b, q) > 0 {
            got.push(b.r(q, RXEXIT));
        }
    }
    for _ in 0..200 {
        b.run_for(100);
        while rx_level(&mut b, q) > 0 {
            got.push(b.r(q, RXEXIT));
        }
    }
    assert_eq!(got, [&words[..], &[0x11]].concat());
    // 128 bits without a gap, trail, lead, 8 bits, trail.
    assert_eq!(
        b.edges(q, "SLSO1", t),
        [(200, false), (200 + 100 + 12_800 + 200 + 800 + 100, true)]
    );
    assert_eq!(b.edges(q, "SCLK", t).len(), 2 * 136);
    assert_eq!(b.r(q, STATUS) & 0x1FF, 0);
}

#[test]
fn xxl_mode_takes_its_length_from_xxlcon() {
    let (mut b, q) = master(ECON, 0);
    b.w(q, XXLCON, 6 - 1);
    b.w(q, BACONENTRY, BACON | BYTES | LAST | bits(1));
    b.w(q, DATAENTRY, 0x1122_3344);
    b.w(q, DATAENTRY, 0x5566);
    b.run_for(10_000);
    assert_eq!(b.edges(q, "SCLK", SimTime(1_000_000)).len(), 2 * 48);
    assert_eq!([b.r(q, RXEXIT), b.r(q, RXEXIT)], [0x1122_3344, 0x5566]);
}

/// The clock stops within a frame until data arrives. The timeout is 2^(0 + 6) cycles.
#[test]
fn an_empty_fifo_leads_to_the_expect_phase() {
    let (mut b, q) = master(ECON, 0x1FF | 1 << 12 | 6 << 23);
    b.set_bits(q, GLOBALCON, 15 << 10, 0);
    let t = b.now;
    b.w(q, BACONENTRY, BACON | bits(8));
    b.w(q, DATAENTRY, 0x12);
    b.run_for(1300);
    assert_eq!(b.r(q, STATUS) >> 28, 6);
    b.run_for(1000);
    assert_eq!(b.services(q, "PT", t), [1200]);
    assert_eq!(b.services(q, "ERR", t), [1200 + 64 * 5]);
    assert_eq!(b.r(q, STATUS) & 0x1FF, 0x80);
    b.w(q, BACONENTRY, BACON | LAST | bits(8));
    b.w(q, DATAENTRY, 0x34);
    b.run_for(2000);
    assert_eq!([b.r(q, RXEXIT), b.r(q, RXEXIT)], [0x12, 0x34]);
    assert_eq!(b.edges(q, "SLSO1", t), [(200, false), (2300 + 1000, true)]);
}

#[test]
fn phase_transition_and_user_interrupts() {
    // PT1 at the start and PT2 at the end of the frame.
    let (mut b, q) = master(ECON, 1 << 11 | 1 << 12 | 1 << 15 | 2 << 20 | 5 << 23);
    let t = b.now;
    b.w(q, BACONENTRY, BACON | LAST | bits(8) | 1 << 20);
    b.w(q, DATAENTRY, 0);
    b.run_for(3000);
    assert_eq!(b.services(q, "PT", t), [200, 1200]);
    assert_eq!(b.services(q, "U", t), [200]);
    assert_eq!(b.r(q, STATUS) & 0x9800, 0x9800);
    b.w(q, FLAGSCLEAR, 0xFFFF);
    assert_eq!(b.r(q, STATUS) & 0xFFFF, 0);
}

/// Even parity of 0x01 is one. A line that stays high is right for it and wrong for 0xFF.
#[test]
fn parity_bit() {
    let (mut b, q) = master(ECON | 1 << 14, 0);
    let t = b.now;
    b.w(q, BACONENTRY, BACON | LAST | bits(8));
    b.w(q, DATAENTRY, 0x01);
    b.run_for(3000);
    assert_eq!(b.edges(q, "SCLK", t).len(), 18);
    assert_eq!(b.edges(q, "MTSR", t), [(300 + 700, true)]);
    assert_eq!((b.r(q, RXEXIT), b.r(q, STATUS) & 0x1FF), (1, 0));
    b.w(q, PISEL, 1);
    b.set(q, "MRSTB", true);
    b.w(q, DATAENTRY, 0x01);
    b.run_for(3000);
    assert_eq!((b.r(q, RXEXIT), b.r(q, STATUS) & 0x1FF), (0xFF, 1));
}

#[test]
fn fifo_errors() {
    let (mut b, q) = master(ECON, 0);
    b.set_bits(q, GLOBALCON, 1 << 24, 0);
    assert_eq!(b.r(q, RXEXIT), 0);
    assert_eq!(b.r(q, STATUS) & 0x1FF, 0x40);
    b.w(q, BACONENTRY, BACON | LAST | bits(8));
    (0..5).for_each(|n| b.w(q, DATAENTRY, n));
    assert_eq!(b.r(q, STATUS) & 0x1FF, 0x48);
    assert_eq!(b.r(q, STATUS) >> 16 & 7, 4);
    b.set_bits(q, GLOBALCON, 1 << 24, 1 << 24);
    b.run_for(1000);
    b.w(q, DATAENTRY, 4);
    b.run_for(10_000);
    assert_eq!(b.r(q, STATUS) & 0x1FF, 0x68);
    assert_eq!([(); 4].map(|()| b.r(q, RXEXIT)), [0, 1, 2, 3]);
    b.set_bits(q, GLOBALCON, 1 << 30, 1 << 30);
    assert_eq!(b.r(q, STATUS) >> 16 & 0x3F, 0);
}

/// The word of the device comes back through the selected input.
#[test]
fn a_device_answers() {
    for cph in [0, 1] {
        let (mut b, q) = master(ECON & !(1 << 12) | cph << 12, 0);
        b.w(q, PISEL, 2);
        let mut device = SpiEndpoint::new(SpiFormat {
            latch_on_trailing: cph == 1,
            bits: 16,
            ..SpiFormat::MODE_0
        });
        device.load(0xBEEF);
        b.w(q, BACONENTRY, BACON | LAST | bits(16));
        b.w(q, DATAENTRY, 0x8005);
        let mut got = vec![];
        for _ in 0..600 {
            let last = |name| b.edges(q, name, SimTime::ZERO).last().is_some_and(|e| e.1);
            let (select, clock, data) = (last("SLSO1"), last("SCLK"), last("MTSR"));
            device.select(!select);
            got.extend(device.clock(clock));
            device.data(data);
            b.set(q, "MRSTC", device.output().unwrap_or(true));
            b.run_for(5);
        }
        assert_eq!(got, [0x8005], "CPH {cph}");
        assert_eq!(b.r(q, RXEXIT), 0xBEEF, "CPH {cph}");
    }
}

/// The example SPI_CPU: QSPI1 as master and QSPI2 as slave, on SCLKB, MTSRB and SLSIB.
#[test]
fn master_and_slave_exchange_data() {
    for cph in [0, 1] {
        let mut b = Bench::default();
        let clock = [(Clock::Qspi, 200_000_000)];
        let (m, s) = (b.add(Qspi::new(), &clock), b.add(Qspi::new(), &clock));
        b.wire(&[(m, "SCLK")], &[(s, "SCLKB")]);
        b.wire(&[(m, "MTSR")], &[(s, "MTSRB")]);
        b.wire(&[(m, "SLSO1")], &[(s, "SLSIB")]);
        b.wire(&[(s, "MRST")], &[(m, "MRSTA")]);
        let econ = ECON & !(1 << 12) | cph << 12;
        // The slave is configured in master mode and switched at the end.
        b.w(s, 0x00, 8);
        b.w(s, GLOBALCON, 15 << 10 | 1 << 29 | 1 << 30);
        b.w(s, GLOBALCON1, 0x1FF | 1 << 9 | 1 << 10);
        b.w(s, 0x20, econ);
        b.w(s, BACONENTRY, 1 << 21 | bits(8));
        b.w(s, PISEL, 2 << 12 | 1 << 8 | 1 << 4);
        b.w(s, FLAGSCLEAR, 0xFFFF);
        b.set_bits(s, GLOBALCON, 3 << 25, 2 << 25);
        b.set_bits(s, GLOBALCON, 1 << 24, 1 << 24);
        init_master(&mut b, m, econ, 0);

        let (mut out, mut back) = (1..=10u32, (101..=110u32).peekable());
        let (mut slave_got, mut master_got) = (vec![], vec![]);
        b.w(m, BACONENTRY, BACON | LAST | bits(8));
        let mut sent = 0;
        for _ in 0..3000 {
            while back.peek().is_some() && b.r(s, STATUS) >> 16 & 7 < 4 {
                b.w(s, DATAENTRY, back.next().unwrap());
            }
            if b.r(m, STATUS) >> 16 & 7 < 4
                && let Some(word) = out.next()
            {
                b.w(m, DATAENTRY, word);
                sent += 1;
            }
            b.run_for(10);
            while rx_level(&mut b, s) > 0 {
                slave_got.push(b.r(s, RXEXIT));
            }
            while rx_level(&mut b, m) > 0 {
                master_got.push(b.r(m, RXEXIT));
            }
        }
        assert_eq!(sent, 10);
        assert_eq!(slave_got, (1..=10).collect::<Vec<_>>(), "CPH {cph}");
        assert_eq!(master_got, (101..=110).collect::<Vec<_>>(), "CPH {cph}");
        assert_eq!((b.r(m, STATUS) | b.r(s, STATUS)) & 0x1FF, 0);
        // An eleventh word finds no answer in the slave.
        b.w(m, DATAENTRY, 11);
        b.run_for(2000);
        assert_eq!(b.r(s, STATUS) & 0x1FF, 0x10);
    }
}

#[test]
fn registers_take_byte_and_halfword_writes() {
    let (mut b, q) = master(ECON, 0);
    b.call(q, |p, ctx| p.write(SSOC + 2, Width::Half, 0x8001, ctx))
        .unwrap();
    b.call(q, |p, ctx| p.write(SSOC, Width::Byte, 0x01, ctx))
        .unwrap();
    assert_eq!(b.r(q, SSOC), 0x8001_0001);
    // SLSO0 is active high now and idles low.
    assert!(!b.edges(q, "SLSO0", SimTime::ZERO).last().unwrap().1);
}

#[test]
fn what_is_not_modeled_says_so() {
    let (mut b, q) = master(ECON, 0);
    let values = [
        (GLOBALCON, 1 << 25),
        (GLOBALCON, 1 << 15),
        (GLOBALCON1, 1 << 11 | 1 << 20),
        (ECON1, 1 << 30),
        (0xA0, 1),
        (0xA8, 1 << 31),
    ];
    for (offset, value) in values {
        let kind = b.try_write(q, offset, value).unwrap_err().kind;
        assert!(
            matches!(kind, BusErrorKind::Unsupported { .. }),
            "{offset:#x}"
        );
    }
}

#[test]
fn state_and_clock_change_within_a_word() {
    let (mut b, q) = master(ECON, 0);
    let t = b.now;
    b.w(q, BACONENTRY, BACON | LAST | bits(8));
    b.w(q, DATAENTRY, 0x5A);
    // After four bits the clock halves: the other four bits and the trail take twice as long.
    b.run_for(700);
    let mut copy = Qspi::new();
    sim_periph::Peripheral::load(&mut copy, &b.parts[q].save()).unwrap();
    b.parts[q] = Box::new(copy);
    b.call(q, |p, ctx| {
        p.clock_changed(Clock::Qspi, Rate::hz(100_000_000), ctx)
    });
    b.run_for(3000);
    assert_eq!(
        b.edges(q, "SLSO1", t),
        [(200, false), (700 + 800 + 200, true)]
    );
    assert_eq!(b.r(q, RXEXIT), 0x5A);
}

/// Ports of a differential pair, and names that do not exist.
#[test]
fn port_names() {
    let q: Box<dyn sim_periph::Peripheral> = Box::new(Qspi::new());
    assert_eq!(q.port("SCLKN"), q.port("SCLK"));
    assert_eq!(q.port("MRSTCP"), q.port("MRSTC"));
    assert_ne!(q.port("MRSTCN"), q.port("MRSTC"));
    assert!(q.port("SLSO15").is_some());
    for name in ["SLSO16", "MRSTI", "SLSO", "X"] {
        assert_eq!(q.port(name), None, "{name}");
    }
}
