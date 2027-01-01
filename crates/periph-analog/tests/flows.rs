//! Register sequences of the iLLD driver and of the KIT examples, with the values that the
//! default configuration gives at fADC 160 MHz.
mod common;
use common::*;

/// IfxEvadc_Adc_initModule: IfxEvadc_enableModule.
fn init_module(b: &mut Bench) {
    assert_eq!(b.r(CLC) & 2, 2, "disabled after reset");
    b.w(CLC, 0);
    b.poll(CLC, |v| v & 2 == 0);
}

/// IfxEvadc_Adc_initGroup for one group with queue 0, its own master.
fn init_group(b: &mut Bench, n: u32) {
    let open = |b: &mut Bench| b.b(ACCPROT0, 16 + n, 1, 0);
    let close = |b: &mut Bench| b.b(ACCPROT0, 16 + n, 1, 1);
    open(b);
    b.b(g(n, ANCFG), 6, 1, 1);
    b.b(g(n, ANCFG), 2, 1, 1);
    b.w(g(n, BOUND), 0);
    b.b(g(n, ARBCFG), 0, 2, 3);
    b.run(3 * US);
    close(b);
    // 160 MHz to 20 MHz.
    b.b(g(n, ANCFG), 20, 5, 7);

    // IfxEvadc_startupCalibration.
    b.b(ACCPROT2, 16, 1, 0);
    b.b(GLOBCFG, 31, 1, 1);
    b.b(ACCPROT2, 16, 1, 1);
    assert_ne!(b.r(g(n, ARBCFG)) & 1 << 28, 0, "calibration runs");
    for other in [0, 1, 2, 3, 8, 9, 10, 11] {
        b.poll(g(other, ARBCFG), |v| v & 1 << 28 == 0);
    }

    open(b);
    b.b(g(n, ARBPR), 24, 1, 1);
    b.b(g(n, ARBPR), 25, 1, 0);
    b.b(g(n, ARBPR), 26, 1, 0);
    b.b(g(n, ARBCFG), 0, 2, 0);
    b.run(3 * US);
    b.b(g(n, qmr(0)), 2, 1, 0);
    // IfxEvadc_setQueueSlotGatingConfig, gating source 0 and mode "always".
    let q = b.r(g(n, qctrl(0)));
    b.w(g(n, qctrl(0)), q | 1 << 23);
    b.b(g(n, qmr(0)), 0, 2, 1);
    b.b(g(n, qmr(0)), 10, 1, 1);
    b.b(g(n, ARBCFG), 0, 2, 3);
    b.run(US / 5);
    for class in 0..2 {
        b.b(g(n, ICLASS0 + 4 * class), 8, 2, 0);
        // 1 us at 20 MHz without the two fixed cycles.
        b.b(g(n, ICLASS0 + 4 * class), 0, 5, 18);
    }
    close(b);
}

/// IfxEvadc_Adc_initChannel with the result register of the same number.
fn init_channel(b: &mut Bench, n: u32, ch: u32) {
    b.b(ACCPROT0, n, 1, 0);
    b.b(g(n, chctr(ch)), 16, 4, ch);
    b.b(g(n, chctr(ch)), 21, 1, 0);
    b.b(g(n, rcr(ch)), 24, 1, 0);
    b.b(ACCPROT0, n, 1, 1);
}

/// IfxEvadc_Adc_addToQueue with IFXEVADC_QUEUE_REFILL.
fn add(b: &mut Bench, n: u32, ch: u32) {
    b.w(g(n, qinr(0)), ch | 1 << 5);
}
/// IfxEvadc_Adc_startQueue.
fn start(b: &mut Bench, n: u32) {
    b.b(g(n, qmr(0)), 9, 1, 1);
}

#[test]
fn single_channel_example() {
    let mut b = Bench::new();
    init_module(&mut b);
    init_group(&mut b, 0);
    init_channel(&mut b, 0, 0);
    b.volts("G0CH0", 1_000_000);
    add(&mut b, 0, 0);
    start(&mut b, 0);
    // 1 V of 5 V is 819.2 LSB.
    let v = b.result(0, 0);
    assert_eq!((v & 0xFFFF, v >> 20 & 0x1F, v >> 28 & 3), (819, 0, 0));
    // The refilled entry goes on with the new level.
    b.volts("G0CH0", 4_000_000);
    b.result(0, 0);
    assert_eq!(b.result(0, 0) & 0xFFFF, 3276);
}

#[test]
fn queued_scan_example_with_polling_and_interrupts() {
    let mut b = Bench::new();
    init_module(&mut b);
    init_group(&mut b, 8);
    for ch in [7, 6, 5] {
        init_channel(&mut b, 8, ch);
        // IfxEvadc_enableServiceRequest and the result node pointer to group line 1.
        b.b(g(8, rcr(ch)), 31, 1, 1);
        b.b(g(8, REVNP0), 4 * ch, 4, 1);
    }
    b.volts("G8CH7", 2_500_000);
    b.volts("G8CH6", 3_300_000);
    b.volts("G8CH5", 1_234_560);
    for ch in [7, 6, 5] {
        add(&mut b, 8, ch);
    }
    start(&mut b, 8);
    // 2048, 2703.36 and 1011.35 LSB.
    for (ch, code) in [(7, 2048), (6, 2703), (5, 1011)] {
        let v = b.result(8, ch);
        assert_eq!((v & 0xFFFF, v >> 20 & 0x1F), (code, ch));
    }
    let times: Vec<u64> = b.requests.iter().map(|r| r.0).collect();
    assert_eq!(b.taken(), ["G8SR1"; 3]);
    // STCS 18 samples for 50 cycles. 63 cycles of 50 ns and 3 of 6.25 ns.
    assert_eq!(times[1] - times[0], 3_168_750);
    assert_eq!(times[2] - times[1], 3_168_750);
    // All three are still queued: the background scan goes on.
    assert_eq!(b.r(g(8, qsr(0))) & 0x2F, 2);
    b.run(100 * US);
    assert_eq!(b.taken().len(), 31);
}

/// ADC_Filtering_1: accumulation of four, and two filters.
#[test]
fn filtering_example() {
    let mut b = Bench::new();
    init_module(&mut b);
    init_group(&mut b, 8);
    for (ch, register) in [(7, 1), (6, 0), (5, 15), (4, 7)] {
        b.b(g(8, chctr(ch)), 16, 4, register);
        b.volts(&format!("G8CH{ch}"), 2_500_000);
    }
    b.b(g(8, rcr(0)), 16, 4, 3);
    b.b(g(8, rcr(15)), 20, 2, 1);
    b.b(g(8, rcr(15)), 16, 4, 15);
    b.b(g(8, rcr(7)), 20, 2, 1);
    b.b(g(8, rcr(7)), 16, 4, 4);
    for ch in [7, 6, 5, 4] {
        add(&mut b, 8, ch);
    }
    start(&mut b, 8);
    assert_eq!(b.result(8, 1) & 0xFFFF, 2048);
    // VF set and DRC 0, as the example waits for it.
    let sum = b.poll(g(8, res(0)), |v| v & VF != 0 && v & 0xF_0000 == 0);
    assert_eq!(sum & 0xFFFF, 4 * 2048);
    b.run(400 * US);
    // Both filters have a gain of 4. The IIR filter truncates its feedback.
    let iir = b.r(g(8, resd(15))) & 0xFFFF;
    assert!((8190..=8192).contains(&iir), "{iir}");
    // DRCTR 4 is a 1, b 0, c 2, a gain of 3.
    assert_eq!(b.r(g(8, resd(7))) & 0xFFFF, 3 * 2048);
}

/// BMETAL EVADC example set-up: fADCI 40 MHz, STCS 31, no post-calibration.
fn bare_metal(b: &mut Bench, groups: &[u32]) {
    b.w(CLC, 0);
    for &n in groups {
        b.w(g(n, ANCFG), 1 << 2 | 1 << 6 | 1 << 19 | 3 << 20);
        b.w(g(n, ICLASS0), 0x1F);
    }
}

#[test]
fn daisy_chain_example_runs_through_three_groups() {
    let mut b = Bench::new();
    bare_metal(&mut b, &[0, 2, 3]);
    for n in [0, 2, 3] {
        b.b(g(n, ARBCFG), 0, 2, 3);
    }
    b.run(3 * US);
    b.w(GLOBCFG, 1 << 31);
    for n in [0, 2, 3] {
        b.poll(g(n, ARBCFG), |v| v & 1 << 28 == 0);
    }
    const EVENT: u32 = 1 << 6;
    const EXTERNAL: u32 = 1 << 7;
    b.w(g(2, qinr(1)), EXTERNAL);
    b.w(g(2, qinr(1)), 3 | EVENT);
    b.w(g(3, qinr(1)), 1 | EVENT | EXTERNAL);
    b.w(g(0, qinr(1)), 6 | EXTERNAL);
    b.w(g(0, qinr(1)), 2);
    b.w(g(0, qinr(1)), 4 | EVENT);
    b.w(g(2, qctrl(1)), 0);
    b.w(g(3, qctrl(1)), 1 << 6 | 1 << 13 | 1 << 15);
    b.w(g(0, qctrl(1)), 2 << 6 | 1 << 13 | 1 << 15);
    for n in [2, 3, 0] {
        b.b(g(n, qmr(1)), 0, 2, 1);
        b.b(g(n, qmr(1)), 2, 1, 1);
    }
    let order = [(2, 0), (2, 3), (3, 1), (0, 6), (0, 2), (0, 4)];
    for (n, ch) in order {
        b.b(g(n, chctr(ch)), 16, 4, ch);
        b.b(g(n, rcr(ch)), 31, 1, 1);
        b.volts(&format!("G{n}CH{ch}"), 1_000_000 * i64::from(ch));
    }
    for n in [2, 3, 0] {
        b.b(g(n, ARBPR), 25, 1, 1);
    }
    b.b(g(2, qmr(1)), 9, 1, 1);
    let begin = b.now;
    for (i, (n, ch)) in order.into_iter().enumerate() {
        let v = b.result(n, ch);
        assert_eq!((v >> 20 & 0x1F, v >> 28 & 3), (ch, 1));
        // The conversion time in the description of EVADC_DataModification.
        assert_eq!(b.now - begin, 6_793_750 * (i as u64 + 1));
    }
    b.run(100 * US);
    assert!(b.pending.is_empty(), "the chain ends");
}

#[test]
fn master_slave_example_converts_four_groups_at_once() {
    let mut b = Bench::new();
    b.w(CLC, 0);
    for n in 0..4 {
        b.w(g(n, ICLASS0), 0x1F);
        for ch in [0, 4, 1] {
            b.b(g(n, chctr(ch)), 16, 4, ch);
        }
    }
    b.b(g(3, chctr(1)), 16, 4, 5);
    b.b(g(2, ARBPR), 25, 1, 1);
    bare_metal(&mut b, &[0, 1, 2, 3]);
    for (n, select) in [(2, 0), (0, 2), (1, 2), (3, 3)] {
        b.w(g(n, SYNCTR), select | 7 << 4);
    }
    for ch in [0, 1, 4] {
        b.b(g(2, chctr(ch)), 10, 1, 1);
    }
    b.b(g(2, ARBCFG), 0, 2, 3);
    b.run(3 * US);
    assert_eq!(b.r(g(0, ARBCFG)) >> 16 & 3, 3, "ANONS follows the master");
    b.w(GLOBCFG, 1 << 31);
    for n in 0..4 {
        b.poll(g(n, ARBCFG), |v| v & 1 << 28 == 0);
    }
    b.b(g(2, qmr(1)), 0, 2, 1);
    b.b(g(3, ALIAS), 8, 5, 5);
    for n in 0..4_i64 {
        for ch in [0, 1, 4, 5] {
            b.volts(&format!("G{n}CH{ch}"), 1_000_000 * n + 100_000 * ch);
        }
    }
    b.w(g(2, qinr(1)), 1 << 7);
    b.w(g(2, qinr(1)), 4);
    b.w(g(2, qinr(1)), 1);
    b.b(g(2, qmr(1)), 9, 1, 1);
    let begin = b.now;
    b.run(1000);
    assert_ne!(b.r(g(0, ARBCFG)) & 1 << 25, 0, "SYNRUN");
    for (i, ch) in [0, 4, 1].into_iter().enumerate() {
        for n in 0..4 {
            // Group 3 converts channel 5 for a request of channel 1.
            let (register, input) = if (n, ch) == (3, 1) { (5, 5) } else { (ch, ch) };
            let v = b.result(n, register);
            let microvolts = 1_000_000 * n + 100_000 * input;
            assert_eq!(
                v & 0xFFFF,
                (u64::from(microvolts) * 4096 / 5_000_000) as u32
            );
            assert_eq!(b.now - begin, 6_793_750 * (i as u64 + 1));
        }
    }
}

/// ADC_Filtering_1_KIT_TC397_TFT: no channel is synchronized, and each group has its own queue.
#[test]
fn followers_convert_their_own_queues() {
    let mut b = Bench::running(&[0, 1, 2]);
    for n in [1, 2] {
        b.w(g(n, SYNCTR), 1 | 1 << 4);
    }
    for (n, ch) in [(0, 3), (1, 5), (2, 4)] {
        b.volts(&format!("G{n}CH{ch}"), 1_250_000 * (i64::from(n) + 1));
        add(&mut b, n, ch);
    }
    for _ in 0..2 {
        for (n, ch) in [(0, 3), (1, 5), (2, 4)] {
            assert_eq!(b.result(n, ch) & 0xFFFF, 1024 * (n + 1));
        }
    }
}

/// The master has the higher number, so the follower is the first to look for work.
#[test]
fn a_busy_follower_lets_a_synchronized_request_through() {
    let mut b = Bench::running(&[0, 1]);
    b.w(g(0, SYNCTR), 1 | 1 << 4);
    b.b(g(1, chctr(2)), 10, 1, 1);
    // Queue 2 of the follower has the highest priority and cancels others.
    b.w(g(0, ARBPR), 7 << 24 | 0xB << 8);
    for (input, volts) in [
        ("G0CH7", 1_250_000),
        ("G0CH2", 2_500_000),
        ("G1CH2", 3_750_000),
    ] {
        b.volts(input, volts);
    }
    b.w(g(0, qinr(2)), 7 | 1 << 5);
    b.run(10 * US);
    b.result(0, 7);
    b.w(g(1, qinr(0)), 2);
    assert_eq!(b.result(1, 2) & 0xFFFF, 3072);
    assert_eq!(b.result(0, 2) & 0xFFFF, 2048);
    // The queue of the follower goes on.
    b.run(10 * US);
    b.result(0, 7);
    assert_eq!(b.result(0, 7) & 0xFFFF, 1024);
    assert!(b.unsupported.is_empty());
}

/// EVADC_Diagnostics: internal voltages through ALIAS.
#[test]
fn diagnostics_example() {
    let mut b = Bench::running(&[0]);
    b.b(g(0, ARBCFG), 0, 2, 0);
    b.b(g(0, ARBPR), 26, 1, 0);
    b.b(g(0, qmr(2)), 0, 2, 0);
    b.b(g(0, qmr(2)), 8, 1, 1);
    b.b(g(0, qmr(2)), 10, 1, 1);
    b.b(g(0, ALIAS), 0, 5, 24);
    b.b(g(0, ALIAS), 8, 5, 29);
    b.b(0x164, 0, 4, 1);
    // Half of VDDM, then VDDK.
    b.w(g(0, qinr(2)), 1 << 12 | 2 << 13);
    b.w(g(0, qinr(2)), 1);
    b.b(g(0, ARBCFG), 0, 2, 3);
    b.b(g(0, qmr(2)), 0, 2, 1);
    b.b(g(0, ARBPR), 26, 1, 1);
    assert_eq!(b.result(0, 0) & 0xFFFF, 2048);
    // 1.25 V, the middle of the range in the data sheet.
    assert_eq!(b.result(0, 1) & 0xFFFF, 1024);
    assert!(b.adc.floating_inputs().is_empty());
}
