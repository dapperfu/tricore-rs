//! Register sequences of the iLLD ATOM drivers. CMU_CLK0 is 100 MHz: one clock is 10 ns.
mod common;
use common::{Bench, NS};
use periph_timer::{Gtm, GtmDevice};
use proptest::prelude::*;
use sim_periph::Clock;
use tricore_memory::BusErrorKind;

const ATOM0: u32 = 0xE_8000;
const CTRL: u32 = 0x04;
const SR0: u32 = 0x08;
const SR1: u32 = 0x0C;
const CM0: u32 = 0x10;
const CM1: u32 = 0x14;
const CN0: u32 = 0x18;
const IRQ_EN: u32 = 0x24;
const IRQ_MODE: u32 = 0x2C;
const AGC_GLB: u32 = ATOM0 + 0x40;
const AGC_ENDIS: u32 = ATOM0 + 0x44;
const AGC_ENDIS_STAT: u32 = ATOM0 + 0x48;
const AGC_OUTEN: u32 = ATOM0 + 0x50;
const AGC_OUTEN_STAT: u32 = ATOM0 + 0x54;
const AGC_FUPD: u32 = ATOM0 + 0x58;

const SOMP: u32 = 2;
const SL: u32 = 1 << 11;

fn ch(n: u32, reg: u32) -> u32 {
    ATOM0 + 0x80 * n + reg
}
/// TOUT0 selects ATOM0 channel 0 with value 2.
fn bench() -> Bench<Gtm> {
    let mut b = Bench::new(Gtm::new(GtmDevice::Tc37x), Clock::Gtm, 200_000_000);
    b.write(0x9_FD00, 0);
    b.write(0x300, 2);
    b.write(0x9_FD60, 2);
    b.now = 100 * NS;
    b
}
/// `IfxGtm_Atom_Pwm_init`
fn pwm_init(b: &mut Bench<Gtm>, period: u32, duty: u32) {
    b.write(ch(0, CTRL), SOMP);
    b.write(ch(0, CTRL), SOMP | SL);
    b.write(AGC_FUPD, 2 | 2 << 16);
    b.write(AGC_ENDIS, 2);
    b.write(AGC_OUTEN, 2);
    b.write(AGC_GLB, 1 << 16);
    b.write(ch(0, SR0), period);
    b.write(ch(0, SR1), duty);
    b.write(AGC_GLB, 2 << 16);
    b.write(AGC_GLB, 1);
}

#[test]
fn atom_pwm_with_a_24_bit_period() {
    let mut b = bench();
    b.write(ch(0, IRQ_MODE), 2);
    b.write(ch(0, IRQ_EN), 1);
    let start = b.now;
    pwm_init(&mut b, 100_000, 30_000);
    b.run(1_500_000 * NS);
    let expected = [(300_000, false), (1_000_000, true), (1_300_000, false)];
    assert_eq!(
        b.edges("TOUT0", start + 1),
        expected.map(|(t, level)| (start + t * NS, level))
    );
    assert_eq!(b.services("ATOM0SR0"), [start + 1_000_000 * NS]);
    assert_eq!(b.read(ch(0, CN0)), 50_000);
}

#[test]
fn immediate_mode_follows_the_control_register() {
    let mut b = bench();
    b.write(AGC_OUTEN_STAT, 2);
    b.write(AGC_ENDIS_STAT, 2);
    b.write(ch(0, CTRL), SL | 1 << 4);
    b.log.clear();
    let start = b.now;
    b.run(100 * NS);
    b.write(ch(0, CTRL), SL);
    b.run(100 * NS);
    b.write(ch(0, CTRL), SL | 1 << 4);
    let expected = [(start + 100 * NS, false), (start + 200 * NS, true)];
    assert_eq!(b.edges("TOUT0", 0), expected);
}

#[test]
fn other_modes_say_that_they_are_not_modeled() {
    let mut b = bench();
    for mode in [1, 3] {
        let kind = b.refused(ch(0, CTRL), mode);
        assert!(matches!(kind, BusErrorKind::Unsupported { .. }));
    }
}

proptest! {
    /// Each step of a software model gives the level of the next clock.
    #[test]
    fn edges_agree_with_a_clock_by_clock_model(
        period in 2u32..40,
        duty in 0u32..45,
        reads in prop::collection::vec(1u64..300, 1..12),
    ) {
        let mut b = bench();
        b.write(ch(0, CTRL), SOMP | SL);
        b.write(ch(0, CM0), period);
        b.write(ch(0, CM1), duty);
        b.write(AGC_OUTEN_STAT, 2);
        b.write(AGC_ENDIS_STAT, 2);
        let start = b.now;
        for clocks in reads {
            b.run(clocks * 10 * NS);
            // Reading at any time must not disturb the channel.
            let count = ((b.now - start) / (10 * NS)) as u32 % period;
            prop_assert_eq!(b.read(ch(0, CN0)), count);
        }
        let clocks = (b.now - start) / (10 * NS);
        let mut expected = Vec::new();
        let mut level = true;
        for n in 1..=clocks {
            let next = (n % u64::from(period)) < u64::from(duty);
            // The first period starts without a compare match at zero.
            if next != level && n >= u64::from(period) {
                expected.push((start + n * 10 * NS, next));
            }
            level = next;
        }
        let from = start + u64::from(period) * 10 * NS;
        let mut edges = b.edges("TOUT0", 0);
        edges.retain(|(t, _)| *t >= from);
        prop_assert_eq!(edges, expected);
    }
}
