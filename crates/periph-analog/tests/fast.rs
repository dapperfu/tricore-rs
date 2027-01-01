//! Fast compare channels.
mod common;
use common::*;
use periph_analog::names::{common_boundary_flag, fast_trigger};

const FCCTRL: u32 = 0x3400;
const FCM: u32 = 0x3404;
const FCRAMP0: u32 = 0x3408;
const FCRAMP1: u32 = 0x340C;
const FCBFL: u32 = 0x3420;
const FCHYST: u32 = 0x3424;
const CPWC: u32 = 1 << 15;
const XTWC: u32 = 1 << 31;
const FCMWC: u32 = 1 << 21;
const ANON: u32 = 1 << 5;
const RUN: u32 = 1;

/// The microvolts in the middle of a 10-bit step at 5 V.
fn step(code: i64) -> i64 {
    (2 * code + 1) * 5_000_000 / 2048
}
fn on() -> Bench {
    let mut b = Bench::new();
    b.w(CLC, 0);
    b
}

/// BMETAL_TC375_ADS_WSS_GTM_TSSM_HW: threshold with hysteresis and CBFLOUT2.
#[test]
fn wheel_speed_example_drives_the_common_boundary_flag() {
    let mut b = on();
    b.volts("FC0CH0", step(100));
    b.w(FCCTRL, 10 | 1 << 5 | 3 << 6 | 3 << 10 | CPWC | XTWC);
    b.w(FCM, ANON | 2 << 8 | FCMWC | 300 << 22);
    b.w(FCBFL, 1 << 16 | 2 << 24);
    b.w(FCHYST, 20 << 2 | 20 << 18);
    b.w(FCM, RUN | ANON | 2 << 8 | 1 << 20 | FCMWC | 300 << 22);
    b.run(5 * US);
    b.triggers.clear();
    // Thresholds 320 and 280.
    for (code, above) in [
        (319, false),
        (320, true),
        (281, true),
        (280, true),
        (279, false),
        (300, false),
    ] {
        b.volts("FC0CH0", step(code));
        b.run(2 * US);
        assert_eq!(b.r(FCBFL) >> 28 & 1 != 0, above, "{code}");
        assert_eq!(b.output("FC0BFLOUT"), Some(above));
    }
    let flag = common_boundary_flag(2);
    assert_eq!(b.triggers, [(flag, true), (flag, false)]);
}

#[test]
fn channel_events_on_switching() {
    for (mode, rise, fall) in [(0, 0, 0), (1, 1, 0), (2, 0, 1), (3, 1, 1)] {
        let mut b = on();
        b.volts("FC0CH0", step(100));
        b.w(FCCTRL, CPWC | mode << 8);
        b.w(FCM, RUN | ANON | FCMWC | 512 << 22);
        b.run(5 * US);
        assert!(b.taken().is_empty());
        b.volts("FC0CH0", step(600));
        b.run(US);
        assert_eq!(b.taken(), vec!["FC0"; rise]);
        b.volts("FC0CH0", step(100));
        b.run(US);
        assert_eq!(b.taken(), vec!["FC0"; fall]);
    }
}

#[test]
fn interval_sets_the_rate_of_comparisons() {
    let mut b = on();
    b.volts("FC0CH0", 0);
    // Service request for each result, every 4 * 16 cycles of 6.25 ns.
    b.w(FCM, RUN | ANON | 3 << 8 | 3 << 16 | FCMWC);
    b.run(5 * US);
    let times: Vec<u64> = b.requests.iter().map(|r| r.0).collect();
    assert!(times.len() > 2);
    assert!(times.windows(2).all(|w| w[1] - w[0] == 400_000));
    // FCM configuration needs FCMWC, FCREF does not.
    b.w(FCM, 77 << 22);
    assert_eq!(b.r(FCM), RUN | ANON | 3 << 8 | 3 << 16 | 77 << 22);
}

#[test]
fn boundary_flag_by_software_inversion_and_lock() {
    let mut b = on();
    b.w(FCBFL, 2 << 12);
    assert_eq!(b.r(FCBFL) & 1, 1);
    assert_eq!(b.output("FC0BFLOUT"), Some(true));
    b.w(FCBFL, 3 << 12 | 1 << 8);
    assert_eq!(b.r(FCBFL) & 1, 0);
    assert_eq!(b.output("FC0BFLOUT"), Some(true), "inverted");
    // Lock mode: BFV replaces the flag while the gate is low.
    b.w(FCBFL, 2 << 12);
    b.w(FCCTRL, XTWC | 2 << 24 | 9 << 16);
    assert_eq!(b.output("FC0BFLOUT"), Some(false));
    b.trigger(fast_trigger(0, 9), true);
    assert_eq!(b.output("FC0BFLOUT"), Some(true));
}

#[test]
fn ramp_moves_the_reference_to_its_end() {
    let mut b = on();
    // Up, started by a write, reference from the ramp counter, service request at the end.
    b.w(FCM, FCMWC | 1 << 2 | 1 << 4 | 1 << 16 | 2 << 18);
    b.w(FCRAMP0, 100 | 1 << 16 | 1 << 31);
    b.w(FCRAMP1, 110);
    let begin = b.now;
    assert_eq!(b.r(FCM) >> 22, 100);
    b.run(3 * 100_000);
    assert_eq!(b.r(FCM) >> 22, 103);
    b.run(50 * US);
    assert_eq!(b.r(FCM) >> 22, 110);
    // The write to FCRAMP0 met stop value 0 and ended at once. Ten steps of 2 * 8 cycles.
    let times: Vec<u64> = b.requests.iter().map(|r| r.0 - begin).collect();
    assert_eq!(times, [0, 10 * 100_000]);
}

#[test]
fn gate_selects_one_of_two_references() {
    let mut b = on();
    b.w(FCCTRL, XTWC | 1 << 24 | 8 << 16);
    b.w(FCM, FCMWC | 1 << 18);
    b.w(FCRAMP0, 700);
    b.w(FCRAMP1, 200);
    assert_eq!(b.r(FCM) >> 22, 200);
    b.trigger(fast_trigger(0, 8), true);
    assert_eq!(b.r(FCM) >> 22, 700);
}

#[test]
fn associated_converter_writes_the_reference() {
    let mut b = Bench::running(&[1]);
    b.w(FCM + 0x100, FCMWC | 3 << 18);
    b.b(g(1, chctr(2)), 16, 4, 15);
    b.volts("G1CH2", 2_500_000);
    b.w(g(1, qinr(0)), 2);
    b.run(US);
    // 2048 of 4096 is 512 of 1024.
    assert_eq!(b.r(FCM + 0x100) >> 22, 512);
}
