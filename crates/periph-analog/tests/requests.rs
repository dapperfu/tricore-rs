//! Queues, triggers, gates, arbitration and events.
mod common;
use common::*;
use periph_analog::names::{group_gate, group_trigger};
use sim_periph::Peripheral;

/// Channels of finished conversions on group 0, in order, for `time`.
fn log(b: &mut Bench, time: u64) -> Vec<u32> {
    let end = b.now + time;
    let mut channels = Vec::new();
    while b.now < end {
        b.run(6_250);
        let flags = b.r(g(0, VFR));
        for ch in (0..16).filter(|ch| flags >> ch & 1 != 0) {
            b.r(g(0, res(ch)));
            channels.push(ch);
        }
    }
    channels
}

#[test]
fn queue_fill_level_and_overflow() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, qmr(0)), 0);
    assert_eq!(b.r(g(0, qsr(0))) & 0x2F, 1 << 5);
    b.w(g(0, qinr(0)), 1 | 1 << 6);
    assert_eq!(b.r(g(0, qsr(0))) & 0x2F, 0);
    assert_eq!(b.r(g(0, q0r(0))), 1 | 1 << 6 | 1 << 8);
    for _ in 0..8 {
        b.w(g(0, qinr(0)), 2);
    }
    // IfxEvadc_getQueueStatus calls a queue with FILL 7 full.
    assert_eq!(b.r(g(0, qsr(0))) & 0x2F, 7);
    b.w(g(0, qmr(0)), 1 << 8);
    assert_eq!(b.r(g(0, qsr(0))) & 0x2F, 6);
    assert_eq!(b.r(g(0, q0r(0))) & 0x1F, 2);
    b.w(g(0, qmr(0)), 1 << 10);
    assert_eq!(b.r(g(0, qsr(0))) & 0x2F, 1 << 5);
}

#[test]
fn external_trigger_edges() {
    // XTMODE, and whether rise and fall start a conversion.
    for (mode, rise, fall) in [(0, 0, 0), (1, 0, 1), (2, 1, 0), (3, 1, 1)] {
        let mut b = Bench::running(&[0]);
        b.w(g(0, qctrl(0)), 1 << 15 | mode << 13 | 8 << 8);
        b.w(g(0, qmr(0)), 1 | 1 << 2);
        b.w(g(0, qinr(0)), 3 | 1 << 7 | 1 << 5);
        b.trigger(group_trigger(0, 9), true);
        b.trigger(group_trigger(0, 8), true);
        assert_ne!(b.r(g(0, qctrl(0))) & 1 << 12, 0, "XTLVL");
        assert_eq!(log(&mut b, US).len(), rise);
        b.trigger(group_trigger(0, 8), false);
        assert_eq!(log(&mut b, US).len(), fall);
    }
}

#[test]
fn trigger_needs_entr_and_cev_drops_it() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, qctrl(0)), 1 << 15 | 2 << 13);
    b.w(g(0, qinr(0)), 3 | 1 << 7);
    b.trigger(group_trigger(0, 0), true);
    assert_eq!(b.r(g(0, qsr(0))) & 1 << 8, 0);
    b.w(g(0, qmr(0)), 1 << 2);
    b.trigger(group_trigger(0, 0), false);
    b.trigger(group_trigger(0, 0), true);
    assert_ne!(b.r(g(0, qsr(0))) & 1 << 8, 0, "EV waits for the gate");
    b.w(g(0, qmr(0)), 1 << 2 | 1 << 11 | 1);
    assert!(log(&mut b, US).is_empty());
    b.w(g(0, qmr(0)), 1 << 9 | 1);
    assert_eq!(log(&mut b, US), [3]);
}

#[test]
fn trigger_configuration_needs_its_write_control() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, qctrl(0)), 2 << 13 | 8 << 8 | 5 << 16 | 4);
    assert_eq!(b.r(g(0, qctrl(0))), 4);
    b.w(
        g(0, qctrl(0)),
        1 << 15 | 2 << 13 | 8 << 8 | 1 << 23 | 5 << 16,
    );
    assert_eq!(b.r(g(0, qctrl(0))), 2 << 13 | 8 << 8 | 5 << 16);
}

#[test]
fn gate_level_enables_requests_and_can_trigger() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, qctrl(0)), 1 << 23 | 6 << 16);
    b.w(g(0, qmr(0)), 2);
    b.w(g(0, qinr(0)), 3);
    assert!(log(&mut b, US).is_empty());
    b.trigger(group_gate(0, 6), true);
    assert_ne!(b.r(g(0, qsr(0))) & 1 << 7, 0, "REQGT");
    assert_eq!(log(&mut b, US), [3]);
    b.w(g(0, qmr(0)), 3);
    b.w(g(0, qinr(0)), 4);
    assert!(log(&mut b, US).is_empty());
    b.trigger(group_gate(0, 6), false);
    assert_eq!(log(&mut b, US), [4]);
    // XTSEL 15 takes the selected gate input as trigger.
    b.w(g(0, qctrl(0)), 1 << 15 | 2 << 13 | 15 << 8);
    b.w(g(0, qmr(0)), 1 | 1 << 2);
    b.w(g(0, qinr(0)), 5 | 1 << 7);
    assert!(log(&mut b, US).is_empty());
    b.trigger(group_gate(0, 6), true);
    assert_eq!(log(&mut b, US), [5]);
}

#[test]
fn service_request_1_triggers_inside_the_module() {
    let mut b = Bench::running(&[0, 1]);
    // Group 1 channel 2 finishes and raises C1SR1, trigger input O of group 0.
    b.w(g(1, rcr(2)), 1 << 31);
    b.w(g(1, REVNP0), 5 << 8);
    b.w(g(0, qctrl(0)), 1 << 15 | 2 << 13 | 14 << 8);
    b.w(g(0, qmr(0)), 1 | 1 << 2);
    b.w(g(0, qinr(0)), 3 | 1 << 7);
    b.w(g(1, qinr(0)), 2);
    assert_eq!(log(&mut b, US), [3]);
    assert_eq!(b.taken(), ["C1SR1"]);
}

/// Starts channel 1 on queue 0 and then channel 2 on queue 2 in the middle of it.
fn preempt(priorities: u32, repeat_disable: bool) -> Vec<u32> {
    let mut b = Bench::running(&[0]);
    b.w(g(0, ARBPR), 7 << 24 | priorities);
    b.w(g(0, qmr(0)), 1 | u32::from(repeat_disable) << 16);
    b.w(g(0, qinr(0)), 1);
    b.w(g(0, qinr(0)), 3);
    b.run(100_000);
    b.w(g(0, qinr(2)), 2);
    log(&mut b, 3 * US)
}

#[test]
fn priorities_and_start_modes() {
    const CANCEL_2: u32 = 1 << 11;
    // Wait-for-start: the higher priority goes next.
    assert_eq!(preempt(3 << 8, false), [1, 2, 3]);
    // Cancel-inject-repeat.
    assert_eq!(preempt(3 << 8 | CANCEL_2, false), [2, 1, 3]);
    assert_eq!(preempt(3 << 8 | CANCEL_2, true), [2, 3]);
    // No cancel without a higher priority, and queue 0 goes first.
    assert_eq!(preempt(CANCEL_2, false), [1, 3, 2]);
}

#[test]
fn cancelled_conversion_waits_in_the_backup_stage() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, ARBPR), 7 << 24 | 3 << 8 | 1 << 11);
    b.w(g(0, qinr(0)), 1);
    b.w(g(0, qinr(2)), 2);
    assert_eq!(b.r(g(0, qbur(0))), 1 | 1 << 8);
    b.w(g(0, qmr(0)), 1 | 1 << 8);
    assert_eq!(b.r(g(0, qbur(0))), 0);
    assert_eq!(log(&mut b, 3 * US), [2]);
}

#[test]
fn limit_check_modes() {
    // Band 1000 to 2000. Codes below, at both ends, inside and above.
    let codes = [999, 1000, 1500, 2000, 2001];
    for (mode, expected) in [
        (0, [false; 5]),
        (1, [false, true, true, true, false]),
        (2, [true, false, false, false, true]),
        (3, [true; 5]),
    ] {
        let mut b = Bench::running(&[0]);
        b.w(g(0, BOUND), 1000);
        b.w(0xB8, 2000 << 16);
        // Lower limit from group boundary 0, upper limit from global boundary 1.
        b.w(g(0, chctr(5)), 3 << 6 | mode << 8);
        b.w(g(0, CEVNP0), 3 << 20);
        for (code, expected) in codes.into_iter().zip(expected) {
            b.volts("G0CH5", (2 * code + 1) * 5_000_000 / 8192);
            b.w(g(0, qinr(0)), 5);
            b.run(US);
            assert_eq!(b.r(g(0, CEFLAG)) == 1 << 5, expected, "{mode} {code}");
            assert_eq!(b.taken() == ["G0SR3"], expected);
            b.w(g(0, CEFCLR), 1 << 5);
            assert_eq!(b.r(g(0, CEFLAG)), 0);
        }
    }
}

#[test]
fn flags_and_lines_by_software() {
    let mut b = Bench::running(&[0, 9]);
    b.w(g(0, SEVNP), 2 << 4);
    b.w(g(0, SEFLAG), 2);
    assert_eq!(b.r(g(0, SEFLAG)), 2);
    b.w(g(9, REVNP0), 4);
    b.w(g(9, REFLAG), 1);
    b.w(g(9, SRACT), 1 << 2 | 1 << 11);
    assert_eq!(b.taken(), ["G0SR2", "C1SR0", "G9SR2", "C1SR3"]);
}

#[test]
fn names_of_lines_and_ports() {
    let b = Bench::new();
    for (a, same) in [("CG0SR1", "C0SR1"), ("FC2SR0", "FC2")] {
        assert_eq!(b.adc.irq_line(a), b.adc.irq_line(same));
    }
    for bad in ["G4SR0", "G0SR4", "C2SR0", "FC4", "G00SR0", "SR0", ""] {
        assert!(b.adc.irq_line(bad).is_none(), "{bad}");
    }
    for good in ["G0CH7", "G8CH15", "FC3CH0", "EMUX12", "FC0BFLOUT"] {
        assert!(b.adc.port(good).is_some(), "{good}");
    }
    for bad in [
        "G0CH8", "G7CH0", "FC4CH0", "FC0CH1", "EMUX13", "EMUX2", "G0CH",
    ] {
        assert!(b.adc.port(bad).is_none(), "{bad}");
    }
}

#[test]
fn external_multiplexer_modes() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, ICLASS0), 15 << 16);
    b.w(0x3F0, 0x80);
    let lines = |b: &Bench| {
        (0..3)
            .map(|n| u32::from(b.output(&format!("EMUX0{n}")).unwrap()) << n)
            .sum::<u32>()
    };
    const WRITE: u32 = 1 << 15;
    // Software control, without and with the write control bit.
    b.w(g(0, EMUXCTR), 5);
    assert_eq!(lines(&b), 0);
    b.w(g(0, EMUXCTR), WRITE | 5);
    assert_eq!(lines(&b), 5);
    // Single step from 2 on channel 3. STCE applies when the setting changes.
    b.w(g(0, EMUXCTR), WRITE | 3 << 20 | 2 << 4 | 2);
    for (setting, sample) in [(2, 15), (1, 15), (0, 15), (2, 15)] {
        let begin = b.now;
        b.w(g(0, qinr(0)), 3);
        assert_eq!(lines(&b), setting);
        assert_eq!(b.result(0, 3) >> 25 & 7, setting);
        assert_eq!(b.now - begin, (15 + sample) * 25_000 + 18_750);
    }
    // Other channels use STCS and leave the lines alone.
    let begin = b.now;
    b.w(g(0, qinr(0)), 4);
    assert_eq!(b.result(0, 4) >> 25 & 7, 0);
    assert_eq!(b.now - begin, 393_750);
    assert_eq!(lines(&b), 2);
    // One request runs the whole sequence, in Gray code, and ends with one source event.
    b.w(g(0, EMUXCTR), WRITE | 3 << 20 | 1 << 12 | 3 << 4 | 3);
    b.w(g(0, qinr(0)), 3 | 1 << 6);
    for (setting, gray) in [(3, 2), (2, 3), (1, 1), (0, 0)] {
        assert_eq!(lines(&b), gray);
        assert!(b.taken().is_empty());
        assert_eq!(b.result(0, 3) >> 25 & 7, setting);
    }
    assert_eq!(b.taken(), ["G0SR0"]);
}
