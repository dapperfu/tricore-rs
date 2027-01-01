//! Repeatable runs, saved states, and stops for a debugger.
mod rig;
use rig::{MS, Rig, Trace, US, at, link};
use sim_mcu::{Silent, Stop};
use sim_nets::Drive;
use tricore_firmware as fw;

/// The run, and the complete state at its end.
fn outcome(elf: &[u8], ps: u64) -> (Trace, Vec<u8>) {
    let mut rig = Rig::new(elf);
    rig.run_to(ps);
    let state = rig.mcu.save().unwrap();
    (rig.trace, state)
}

#[test]
fn two_runs_are_equal() {
    for elf in [fw::MULTICORE, fw::UART_HELLO, fw::ADC_LED] {
        assert!(outcome(elf, 3 * MS) == outcome(elf, 3 * MS));
    }
}

/// How a run is cut into pieces does not change the pins.
#[test]
fn small_pieces_give_the_same_pins() {
    let whole = outcome(fw::UART_HELLO, 3 * MS).0;
    let mut rig = Rig::new(fw::UART_HELLO);
    for n in 1..=3000 {
        rig.run_to(n * US);
    }
    assert_eq!(rig.trace, whole);
}

#[test]
fn a_restored_device_continues_in_the_same_way() {
    // In the middle of a character, a frame and a conversion, and with three CPUs.
    for (elf, ps) in [
        (fw::UART_HELLO, 1_234_567_890),
        (fw::CAN_LOOP, 800 * US + 77),
        (fw::ADC_LED, 900 * US + 5),
        (fw::MULTICORE, 2 * MS + 1),
        (fw::BLINKY_IRQ, 700 * US),
    ] {
        let mut rig = Rig::new(elf);
        rig.run_to(ps);
        let state = rig.mcu.save().unwrap();
        let mut other = Rig::new(fw::SELFTEST);
        other.run_to(MS);
        other.mcu.restore(&state).unwrap();
        assert!(other.mcu.save().unwrap() == state);
        rig.trace = Trace::default();
        other.trace = Trace::default();
        rig.run_to(5 * MS);
        other.run_to(5 * MS);
        assert_eq!(rig.trace, other.trace);
        assert!(rig.mcu.save().unwrap() == other.mcu.save().unwrap());
    }
}

#[test]
fn damaged_states_are_refused() {
    let mut rig = Rig::new(fw::BLINKY);
    let state = rig.mcu.save().unwrap();
    assert!(rig.mcu.restore(&[]).is_err());
    assert!(rig.mcu.restore(&state[..state.len() / 2]).is_err());
    let mut other = state.clone();
    other[0] ^= 1;
    assert!(rig.mcu.restore(&other).unwrap_err().contains("version"));
    rig.mcu.restore(&state).unwrap();
    rig.run_to(MS);
}

#[test]
fn breakpoints_stop_before_the_instruction_once() {
    let mut rig = Rig::new(fw::BLINKY);
    let main = rig.address("main");
    assert!(rig.mcu.breakpoints_mut().add(main));
    let stop = rig.mcu.run_until(at(MS), &mut Silent);
    assert_eq!(stop, Stop::Breakpoint { core: 0, pc: main });
    assert_eq!(rig.mcu.core(0).unwrap().regs().pc, main);
    let count = rig.mcu.instructions(0);
    assert_eq!(rig.mcu.step(0, &mut Silent), Stop::Stepped);
    assert_eq!(rig.mcu.instructions(0), count + 1);
    assert_eq!(rig.mcu.run_until(at(MS), &mut Silent), Stop::Limit);
}

#[test]
fn watchpoints_report_the_access() {
    let mut rig = Rig::new(fw::BLINKY);
    let ticks = rig.address("blinky_ticks");
    rig.mcu.breakpoints_mut().add_watch(ticks, 4, false, true);
    // The startup clears the memory first.
    for expected in [0, 16_666_500] {
        match rig.mcu.run_until(at(MS), &mut Silent) {
            Stop::Watchpoint {
                core: 0,
                address,
                write: true,
                ..
            } => assert_eq!(rig.mcu.canonical(0, address), ticks),
            other => panic!("{other:X?}"),
        }
        assert_eq!(rig.word("blinky_ticks"), expected);
    }
    assert_eq!(rig.mcu.run_until(at(MS), &mut Silent), Stop::Limit);
    assert!(
        rig.mcu
            .breakpoints_mut()
            .remove_watch(ticks, 4, false, true)
    );
    assert!(rig.mcu.breakpoints_mut().is_empty());
}

/// A pin change from outside reaches the net at once, without a run.
#[test]
fn a_stimulus_acts_at_once() {
    let mut rig = Rig::new(fw::BUTTON);
    rig.run_to(MS);
    assert!(rig.high("P00.7"));
    rig.mcu.drive("P00.7", Drive::strong(false)).unwrap();
    assert!(!rig.high("P00.7"));
    assert_eq!(rig.mcu.now(), at(MS));
    assert!(rig.mcu.drive("P99.9", Drive::Released).is_err());
}

/// The observer can answer a change at the time of the change.
#[test]
fn a_requested_stop_keeps_the_time_of_the_event() {
    let mut rig = Rig::new(fw::BLINKY_IRQ);
    rig.trace.stop_at = vec!["P00.5"];
    let mut stops = Vec::new();
    while rig.mcu.run_until(at(1_200 * MS), &mut rig.trace) == Stop::Requested {
        stops.push(rig.mcu.now().as_ps());
    }
    let edges: Vec<u64> = rig.trace.nets["P00.5"]
        .iter()
        .map(|e| e.0.as_ps())
        .collect();
    assert_eq!(stops, edges);
    assert!(stops.len() >= 3);
}

/// Saves again and again while timers, a memory fill, an erase, a page program and idle CPUs are
/// under way, and around resets.
#[test]
fn a_state_in_the_middle_of_activity_continues_in_the_same_way() {
    for (name, object, step) in [
        (
            "timers",
            &include_bytes!("programs/timers.o")[..],
            77_700_001,
        ),
        ("memory", include_bytes!("programs/memory.o"), 40_000_003),
        ("erase", include_bytes!("programs/memory.o"), 30 * MS + 1),
        ("idle", include_bytes!("programs/idle.o"), 333 * US + 1),
        ("smu", include_bytes!("programs/smu.o"), 77_700_001),
        ("boots", include_bytes!("programs/boots.o"), 123 * US + 1),
    ] {
        let elf = link(object);
        let (mut rig, mut other) = (Rig::new(&elf), Rig::new(fw::SELFTEST));
        if name == "smu" {
            // The alarm gives a system reset.
            rig.mcu.load(0xB000_0100, &[6]).unwrap();
        }
        for n in 1..16 {
            rig.run_to(n * step);
            let state = rig.mcu.save().unwrap();
            other.mcu.restore(&state).unwrap();
            assert!(other.mcu.save().unwrap() == state, "{name} {n}");
            (rig.trace, other.trace) = (Trace::default(), Trace::default());
            rig.run_to((n + 1) * step);
            other.run_to((n + 1) * step);
            assert_eq!(rig.trace, other.trace, "{name} {n}");
            let same = rig.mcu.save().unwrap() == other.mcu.save().unwrap();
            assert!(same, "{name} {n}");
        }
    }
}
