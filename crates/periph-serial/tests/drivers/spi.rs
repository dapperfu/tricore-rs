//! Driver `IfxAsclin_Spi` with an SPI device on the pins.
//!
//! fA is 200 MHz, PRESCALER 1, NUMERATOR/DENOMINATOR 1/10 and OVERSAMPLING 7: a tick of 100 ns
//! and a bit of 800 ns. LEAD and STOP are one bit, IDLE is zero.

use crate::bench::Bench;
use periph_serial::Asclin;
use periph_serial::wire::{SpiEndpoint, SpiFormat};
use sim_kernel::SimTime;
use sim_periph::Clock;

fn init(b: &mut Bench, framecon: u32, datlen: u32) -> usize {
    let a = b.add(Asclin::new(), &[(Clock::AsclinFast, 200_000_000)]);
    b.w(a, 0x00, 0);
    b.w(a, 0x14, 4 << 24 | 7 << 16 | 1);
    b.w(a, 0x20, 1 << 16 | 10);
    let width = if datlen > 8 { 2 } else { 1 };
    b.w(a, 0x18, framecon | 1 << 9 | 1 << 12);
    b.w(a, 0x1C, datlen - 1);
    b.w(a, 0x0C, width << 6 | 15 << 8);
    b.w(a, 0x10, width << 6);
    b.set_bits(a, 0x18, 3 << 16, 2 << 16);
    b.w(a, 0x4C, 2);
    b.set_bits(a, 0x10, 3, 3);
    b.set_bits(a, 0x0C, 3, 3);
    a
}

/// Bits of 0xA5, MSB first: 1010 0101.
#[test]
fn a_byte_has_lead_clock_and_trail() {
    let mut b = Bench::default();
    let a = init(&mut b, 1 << 28, 8);
    b.wire(&[(a, "TX")], &[(a, "RXA")]);
    b.run_for(1000);
    let t = b.now;
    b.w(a, 0x44, 0xA5);
    b.run_for(20_000);
    // Lead 800, eight bits, trail 800.
    assert_eq!(b.edges(a, "SLSO", t), [(0, true), (8000, false)]);
    let clock = b.edges(a, "SCLK", t);
    assert_eq!(clock.len(), 16);
    for (i, edge) in clock.iter().enumerate() {
        assert_eq!(*edge, (800 + 400 * i as u64, i % 2 == 0));
    }
    // TX idles high, so the first bit changes nothing. Bits 1, 2, 3, 5, 6 and 7 do.
    let data = [1, 2, 3, 5, 6, 7].map(|n| 800 + 800 * n);
    let changes = b.edges(a, "TX", t);
    assert_eq!(changes.iter().map(|e| e.0).collect::<Vec<_>>(), data);
    assert_eq!(b.r(a, 0x48), 0xA5);
}

#[test]
fn words_exchange_with_a_device() {
    let mut b = Bench::default();
    let a = init(&mut b, 1 << 28, 16);
    b.run_for(1000);
    let t = b.now;
    let (out, answers) = ([0x1234, 0x8001], [0xCAFE, 0x7FFE]);
    for word in out {
        b.w(a, 0x44, word);
    }
    let format = SpiFormat {
        latch_on_trailing: true,
        bits: 16,
        ..SpiFormat::MODE_0
    };
    let mut device = SpiEndpoint::new(format);
    device.load(answers[0]);
    let (mut got, mut seen) = (vec![], 0);
    // Follow the pins every 100 ns tick. The select idles low here because SPOL is zero.
    for _ in 0..400 {
        for (pin, level) in ["SLSO", "TX", "SCLK"]
            .map(|p| (p, b.edges(a, p, SimTime::ZERO).last().is_some_and(|e| e.1)))
        {
            match pin {
                "SLSO" => device.select(level),
                "TX" => device.data(level),
                _ => {
                    if let Some(word) = device.clock(level) {
                        got.push(word);
                        seen += 1;
                        device.load(*answers.get(seen).unwrap_or(&0));
                    }
                }
            }
        }
        b.set(a, "RXA", device.output().unwrap_or(true));
        b.run_for(100);
    }
    assert_eq!(got, out);
    assert_eq!([b.r(a, 0x48), b.r(a, 0x48)], answers);
    // Without an idle delay the select stays active: 2 words of 18 bits.
    assert_eq!(b.edges(a, "SLSO", t), [(0, true), (2 * 18 * 800, false)]);
}

#[test]
fn idle_delay_ends_the_select() {
    let mut b = Bench::default();
    let a = init(&mut b, 2 << 6, 8);
    b.set_bits(a, 0x04, 3 << 26, 3 << 26);
    b.run_for(1000);
    let t = b.now;
    b.w(a, 0x44, 0);
    b.w(a, 0x44, 0);
    b.run_for(40_000);
    // Ten bits selected (low), two bits idle.
    let edges = [(0, false), (8000, true), (9600, false), (17600, true)];
    assert_eq!(b.edges(a, "SLSO", t), edges);
    // The clock idles high.
    assert_eq!(b.edges(a, "SCLK", t)[0], (800, false));
}
