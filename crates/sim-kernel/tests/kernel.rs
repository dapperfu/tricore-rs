//! Verifies TIME-003, TIME-005, TIME-007 to TIME-010, TIME-012, SNAP-007.
use proptest::prelude::*;
use sim_kernel::{Phase, Rate, SchedError, Scheduler, SimTime, TickClock, TimeOverflow};

#[test]
fn simultaneous_events_follow_phase_then_insertion() {
    let mut s = Scheduler::new(16, 100);
    let t = SimTime(5);
    s.schedule(t, Phase::Core, "core").unwrap();
    s.schedule(t, Phase::Net, "net1").unwrap();
    s.schedule(t, Phase::Net, "net2").unwrap();
    s.schedule(SimTime(4), Phase::Core, "early").unwrap();
    let mut out = vec![];
    while let Some((_, e)) = s.pop_due(t).unwrap() {
        out.push(e);
    }
    assert_eq!(out, ["early", "net1", "net2", "core"]);
}

/// All kinds of activity share one queue: a cause runs before what observes it.
/// Verifies TIME-004.
#[test]
fn every_kind_of_activity_is_ordered_on_one_timebase() {
    use Phase::{Clock, Core, Device, Interrupt, Net, Sample, Stimulus};
    // Clock edge, stimulus, peripheral, pad resolution, input sampling, interrupt, core.
    let causal = [Clock, Stimulus, Device, Net, Sample, Interrupt, Core];
    let mut s = Scheduler::new(16, 100);
    for t in [SimTime(20), SimTime(10)] {
        for phase in causal.into_iter().rev() {
            s.schedule(t, phase, phase).unwrap();
        }
    }
    let mut seen = vec![];
    while let Some((key, phase)) = s.pop_due(SimTime(20)).unwrap() {
        assert_eq!(s.now(), key.time);
        seen.push((key.time.as_ps(), phase));
    }
    let at = |t: u64| causal.map(|p| (t, p));
    assert_eq!(seen, [at(10), at(20)].concat());
}

/// The largest time is 2^64 - 1 ps.
/// Verifies DATA-005.
#[test]
fn time_beyond_the_range_is_an_error() {
    assert_eq!(SimTime::MAX.after(0), Ok(SimTime::MAX));
    assert_eq!(SimTime::MAX.after(1), Err(TimeOverflow));
    assert_eq!(SimTime(1).after(u64::MAX), Err(TimeOverflow));
    assert_eq!(SimTime(5).since(SimTime(6)), None);
    // 2^64 = 18 446 744 073 709 551 616.
    assert!(SimTime::from_ns(18_446_744_073_709_551).is_some());
    assert_eq!(SimTime::from_ns(18_446_744_073_709_552), None);
    assert!(SimTime::from_us(18_446_744_073_709).is_some());
    assert_eq!(SimTime::from_us(18_446_744_073_710), None);
    assert!(SimTime::from_ms(18_446_744_073).is_some());
    assert_eq!(SimTime::from_ms(18_446_744_074), None);
    // At 1 Hz a tick is 10^12 ps, so 18 446 744 ticks are the last that fit.
    let clock = TickClock::new(SimTime::ZERO, Rate::hz(1).unwrap());
    assert_eq!(
        clock.edge(18_446_744),
        Ok(SimTime(18_446_744_000_000_000_000))
    );
    assert_eq!(clock.edge(18_446_745), Err(TimeOverflow));
    assert_eq!(clock.edge(u64::MAX), Err(TimeOverflow));
    let late = TickClock::new(SimTime::MAX, Rate::hz(1).unwrap());
    assert_eq!(late.edge(1), Err(TimeOverflow));
}

#[test]
fn boundary_is_inclusive_and_later_events_stay() {
    let mut s = Scheduler::new(16, 100);
    s.schedule(SimTime(10), Phase::Device, 1).unwrap();
    s.schedule(SimTime(11), Phase::Device, 2).unwrap();
    assert_eq!(s.pop_due(SimTime(10)).unwrap().unwrap().1, 1);
    assert!(s.pop_due(SimTime(10)).unwrap().is_none());
    assert_eq!(s.len(), 1);
}

/// Verifies INT-007, TIME-001, TIME-022.
#[test]
fn past_events_queue_limit_and_zero_time_loops_are_errors() {
    let mut s = Scheduler::new(1, 3);
    s.advance_to(SimTime(10)).unwrap();
    assert!(matches!(
        s.schedule(SimTime(9), Phase::Clock, 0),
        Err(SchedError::InPast { .. })
    ));
    let k = s.schedule(SimTime(10), Phase::Clock, 0).unwrap();
    assert_eq!(
        s.schedule(SimTime(10), Phase::Clock, 0),
        Err(SchedError::QueueFull { limit: 1 })
    );
    assert_eq!(s.cancel(k), Some(0));
    for _ in 0..3 {
        s.schedule(SimTime(10), Phase::Clock, 0).unwrap();
        s.pop_due(SimTime(10)).unwrap();
    }
    s.schedule(SimTime(10), Phase::Clock, 0).unwrap();
    assert!(matches!(
        s.pop_due(SimTime(10)),
        Err(SchedError::ZeroTimeLoop { .. })
    ));
}

/// Verifies TIME-001.
#[test]
fn time_cannot_skip_a_queued_event() {
    let mut s = Scheduler::new(4, 4);
    s.schedule(SimTime(5), Phase::Clock, ()).unwrap();
    assert!(s.advance_to(SimTime(6)).is_err());
    assert!(s.advance_to(SimTime(5)).is_ok());
}

#[test]
fn a_third_of_a_hertz_does_not_drift() {
    // 3 Hz: edge 3n falls exactly on n seconds.
    let c = TickClock::new(SimTime::ZERO, Rate::hz(3).unwrap());
    assert_eq!(
        c.edge(3_000_000).unwrap(),
        SimTime(1_000_000_000_000_000_000)
    );
    assert_eq!(c.edge(1).unwrap(), SimTime(333_333_333_334));
}

#[test]
fn restored_scheduler_continues_identically() {
    let mut s = Scheduler::new(8, 8);
    s.schedule(SimTime(3), Phase::Net, 7u8).unwrap();
    s.schedule(SimTime(3), Phase::Clock, 8u8).unwrap();
    let bytes = postcard::to_stdvec(&s).unwrap();
    let mut r: Scheduler<u8> = postcard::from_bytes(&bytes).unwrap();
    for _ in 0..3 {
        assert_eq!(
            s.pop_due(SimTime::MAX).unwrap(),
            r.pop_due(SimTime::MAX).unwrap()
        );
    }
}

proptest! {
    #[test]
    fn edge_and_tick_count_agree(num in 1u64..400_000_000, den in 1u64..1000, n in 0u64..1_000_000) {
        let c = TickClock::new(SimTime(17), Rate::new(num, den).unwrap());
        if let Ok(t) = c.edge(n) {
            prop_assert!(c.ticks_at(t) >= n);
            if n > 0 { prop_assert!(c.ticks_at(SimTime(t.0 - 1)) < n); }
        }
    }
}

/// The short computation for small numbers and the long one give the same exact values.
#[test]
fn tick_clock_is_exact_for_small_and_large_counts() {
    let epoch = SimTime::from_ps(17);
    for (num, den) in [
        (100_000_000, 3),
        (300_000_000, 1),
        (1_843_203, 16),
        (7, u64::MAX),
    ] {
        let clock = TickClock::new(epoch, Rate::new(num, den).unwrap());
        for n in [0, 1, 2, 999_999_999, 10_u64.pow(12), u64::MAX / 7] {
            let scaled = u128::from(n) * u128::from(den);
            let exact = scaled.checked_mul(10_u128.pow(12));
            let exact = exact.map(|v| v.div_ceil(u128::from(num)) + 17);
            let exact = exact.and_then(|v| u64::try_from(v).ok());
            assert_eq!(
                clock.edge(n).ok().map(SimTime::as_ps),
                exact,
                "{num}/{den} {n}"
            );
            let Some(edge) = exact else { continue };
            for ps in [edge - 1, edge, edge + 1]
                .into_iter()
                .filter(|ps| *ps >= 17)
            {
                let ticks =
                    u128::from(ps - 17) * u128::from(num) / (10_u128.pow(12) * u128::from(den));
                let found = clock.ticks_at(SimTime::from_ps(ps));
                assert_eq!(u128::from(found), ticks, "{num}/{den} {ps}");
            }
        }
    }
}
