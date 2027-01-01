//! Codes, alignment, conversion time, clock changes and special inputs.
mod common;
use common::*;
use periph_analog::EvadcConfig;
use sim_periph::{CapabilityStatus, Peripheral};

fn convert(b: &mut Bench, group: u32, entry: u32) -> u32 {
    b.w(g(group, qinr(0)), entry);
    b.result(group, entry & 7) & 0xFFFF
}

#[test]
fn codes_match_hand_calculation_and_clip() {
    let mut b = Bench::running(&[0]);
    // floor(V / 5 V * 4096)
    for (microvolts, code) in [
        (0, 0),
        (1_220, 0),
        (1_221, 1),
        (1_000_000, 819),
        (2_499_999, 2047),
        (2_500_000, 2048),
        (3_300_000, 2703),
        (4_998_779, 4094),
        (4_998_780, 4095),
        (5_000_000, 4095),
        (5_500_000, 4095),
        (-300_000, 0),
    ] {
        b.volts("G0CH2", microvolts);
        assert_eq!(convert(&mut b, 0, 2), code, "{microvolts} uV");
    }
}

#[test]
fn reference_is_a_parameter() {
    let mut b = Bench::with(EvadcConfig::tc33x(3_300_000, 3_300_000));
    b.w(CLC, 0);
    b.w(g(9, ARBCFG), 3);
    b.w(g(9, ARBPR), 1 << 24);
    b.w(g(9, qmr(0)), 1);
    b.volts("G9CH15", 1_000_000);
    b.w(g(9, qinr(0)), 15);
    // 1 / 3.3 * 4096 = 1241.2
    assert_eq!(b.result(9, 0) & 0xFFFF, 1241);
    assert!(b.adc.port("G2CH0").is_none() && b.adc.port("FC0CH0").is_none());
}

#[test]
fn left_alignment_moves_twelve_bits_to_the_top() {
    let mut b = Bench::running(&[0]);
    b.volts("G0CH2", 1_000_000);
    b.b(g(0, chctr(2)), 21, 1, 1);
    assert_eq!(convert(&mut b, 0, 2), 819 << 4);
}

#[test]
fn undriven_input_reads_zero_and_is_reported() {
    let mut b = Bench::running(&[1]);
    b.volts("G1CH3", None);
    assert_eq!(convert(&mut b, 1, 3), 0);
    assert_eq!(b.adc.floating_inputs(), [b.adc.port("G1CH3").unwrap()]);
    let notes = b.adc.capabilities();
    let note = notes
        .iter()
        .find(|c| c.feature == "EVADC undriven inputs")
        .unwrap();
    assert!(note.note.ends_with("G1CH3") && note.status == CapabilityStatus::Partial);
    assert!(b.unsupported.is_empty());
}

#[test]
fn diagnostic_pulls_move_only_open_inputs() {
    let mut b = Bench::running(&[1]);
    const PDD: u32 = 1 << 9;
    const MDPU: u32 = 1 << 11;
    assert_eq!(convert(&mut b, 1, 3 | MDPU), 4095);
    assert_eq!(convert(&mut b, 1, 3 | PDD), 0);
    b.volts("G1CH3", 2_500_000);
    assert_eq!(convert(&mut b, 1, 3 | MDPU), 2048);
    assert!(b.adc.floating_inputs().is_empty());
}

#[test]
fn broken_wire_detection_precharges_to_ground() {
    let mut b = Bench::running(&[1]);
    b.b(g(1, chctr(3)), 28, 3, 0b101);
    assert_eq!(convert(&mut b, 1, 3), 0);
    assert!(b.adc.floating_inputs().is_empty());
}

#[test]
fn channel_0_can_be_the_reference_except_for_fixed_channels() {
    let mut b = Bench::running(&[0]);
    b.volts("G0CH0", 2_500_000);
    for ch in [3, 4] {
        b.volts(&format!("G0CH{ch}"), 1_250_000);
        b.b(g(0, chctr(ch)), 11, 1, 1);
    }
    assert_eq!(convert(&mut b, 0, 3), 2048);
    assert_eq!(convert(&mut b, 0, 4), 1024);
}

/// Time from the request to the result.
fn duration(b: &mut Bench) -> u64 {
    let begin = b.now;
    convert(b, 0, 2);
    b.now - begin
}

#[test]
fn conversion_time_follows_sample_time_and_noise_reduction() {
    let mut b = Bench::running(&[0]);
    b.volts("G0CH2", 0);
    // fADCI 40 MHz: (2 + STC + 13) * 25 ns + 3 * 6.25 ns.
    for (stcs, stc) in [(0, 0), (5, 5), (15, 15), (16, 16), (17, 32), (31, 256)] {
        b.w(g(0, ICLASS0), stcs);
        assert_eq!(
            duration(&mut b),
            (15 + stc) * 25_000 + 18_750,
            "STCS {stcs}"
        );
    }
    // Steps 1, 3 and 7 add 4 * 25 ns + 3 * 6.25 ns each.
    for (cms, steps) in [(1, 1), (2, 3), (3, 7)] {
        b.w(g(0, ICLASS0), cms << 8);
        assert_eq!(duration(&mut b), 393_750 + steps * 118_750, "CMS {cms}");
    }
    // One more cycle for the MSB.
    b.w(g(0, ICLASS0), 0);
    b.b(g(0, ANCFG), 25, 1, 1);
    assert_eq!(duration(&mut b), 418_750);
    // DIVA 0 still divides by 2.
    b.w(g(0, ANCFG), 1 << 6);
    assert_eq!(duration(&mut b), 15 * 12_500 + 18_750);
}

#[test]
fn global_input_class() {
    let mut b = Bench::running(&[0]);
    b.volts("G0CH2", 0);
    b.w(0xA4, 9);
    b.b(g(0, chctr(2)), 0, 2, 3);
    assert_eq!(duration(&mut b), 24 * 25_000 + 18_750);
}

#[test]
fn input_counts_at_the_end_of_the_sample_phase() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, ICLASS0), 15);
    b.volts("G0CH2", 1_000_000);
    b.w(g(0, qinr(0)), 2);
    // 17 cycles of 25 ns.
    b.run(424_000);
    assert_ne!(b.r(g(0, ARBCFG)) & 1 << 31, 0);
    b.volts("G0CH2", 2_500_000);
    b.run(1_000);
    assert_eq!(b.r(g(0, ARBCFG)) >> 30, 1, "busy, no longer sampling");
    b.volts("G0CH2", 0);
    assert_eq!(b.result(0, 2) & 0xFFFF, 2048);
    assert_eq!(b.r(g(0, ARBCFG)) >> 30, 0);
}

#[test]
fn clock_change_and_stop_keep_the_remaining_cycles() {
    let mut b = Bench::running(&[0]);
    b.volts("G0CH2", 0);
    b.w(g(0, ICLASS0), 15);
    b.w(g(0, qinr(0)), 2);
    // 123 cycles of 6.25 ns: 30 * 4 + 3. After 40 of them the clock stops.
    b.run(250_000);
    b.clock(None);
    b.run(10 * US);
    assert!(b.pending.is_empty());
    let begin = b.now;
    b.clock(Some(80_000_000));
    b.result(0, 2);
    assert_eq!(b.now - begin, 83 * 12_500);
}

#[test]
fn hard_suspend_stops_and_soft_suspend_finishes() {
    for (mode, done) in [(0, 2), (1, 0), (2, 1)] {
        let mut b = Bench::running(&[0]);
        b.volts("G0CH2", 0);
        b.w(OCS, 1 << 28 | mode << 24);
        b.w(g(0, rcr(2)), 1 << 31);
        b.w(g(0, qinr(0)), 2);
        b.w(g(0, qinr(0)), 2);
        b.call(|adc, ctx| adc.freeze(true, ctx));
        b.run(50 * US);
        assert_eq!(b.taken().len(), done, "SUS {mode}");
        b.call(|adc, ctx| adc.freeze(false, ctx));
        b.run(50 * US);
        assert_eq!(b.taken().len(), 2 - done);
    }
}

#[test]
fn standby_wakes_up_for_each_request() {
    let mut b = Bench::running(&[0]);
    b.volts("G0CH2", 0);
    b.w(g(0, ARBCFG), 2);
    // Without a request the converter sleeps at once. tWU is 0.2 us, then 3 us.
    for _ in 0..2 {
        assert_eq!(duration(&mut b), 200_000 + 393_750);
    }
    b.w(g(0, ARBCFG), 1);
    assert_eq!(duration(&mut b), 3 * US + 393_750);
}

#[test]
fn unmodeled_requests_are_reported() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, qinr(0)), 9);
    assert_eq!(b.unsupported.len(), 1);
    b.b(g(0, chctr(2)), 12, 4, 1);
    b.w(g(0, qinr(0)), 2);
    assert_eq!(b.unsupported.len(), 2);
}
