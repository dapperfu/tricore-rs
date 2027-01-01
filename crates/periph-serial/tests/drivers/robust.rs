//! Any sequence of guest accesses, pin levels and clock changes leaves the models working.

use crate::bench::Bench;
use periph_serial::{Asclin, I2c, Qspi};
use proptest::prelude::*;
use sim_kernel::{Rate, SimTime};
use sim_nets::Logic;
use sim_periph::{Clock, Port};
use tricore_memory::Width;

#[derive(Clone, Debug)]
enum Action {
    Write(u32, u32),
    Byte(u32, u32),
    Read(u32),
    Input(u16, Option<bool>),
    Clock(Option<u32>),
    Run(u64),
    Reload,
}

/// Mostly register values with few bits set: they pass the checks more often.
fn value() -> impl Strategy<Value = u32> {
    prop_oneof![
        any::<u32>(),
        (0u32..32, 0u32..8).prop_map(|(s, v)| v << s),
        (any::<u32>(), any::<u32>(), any::<u32>()).prop_map(|(a, b, c)| a & b & c),
    ]
}
fn action() -> impl Strategy<Value = Action> {
    let word = (0u32..0x40).prop_map(|n| n * 4);
    prop_oneof![
        8 => (word.clone(), value()).prop_map(|(o, v)| Action::Write(o, v)),
        1 => (0u32..0x100, 0u32..0x100).prop_map(|(o, v)| Action::Byte(o, v)),
        2 => word.prop_map(Action::Read),
        3 => (0u16..70, any::<Option<bool>>()).prop_map(|(p, l)| Action::Input(p, l)),
        1 => any::<Option<u32>>().prop_map(Action::Clock),
        4 => (0u64..200_000).prop_map(Action::Run),
        1 => Just(Action::Reload),
    ]
}

fn run(
    b: &mut Bench,
    clock: Clock,
    actions: &[Action],
    fresh: fn() -> Box<dyn sim_periph::Peripheral>,
) {
    for action in actions {
        match action {
            Action::Write(offset, value) => drop(b.try_write(0, *offset, *value)),
            Action::Byte(offset, value) => {
                drop(b.call(0, |p, ctx| p.write(*offset, Width::Byte, *value, ctx)));
            }
            Action::Read(offset) => drop(b.call(0, |p, ctx| p.read(*offset, Width::Word, ctx))),
            Action::Input(port, level) => {
                let level = level.map_or(Logic::HighZ, Logic::from_bool);
                b.call(0, |p, ctx| p.input(Port(*port), level, ctx));
            }
            Action::Clock(hz) => {
                let rate = hz.and_then(|hz| Rate::hz(u64::from(hz % 300_000_000)));
                b.call(0, |p, ctx| p.clock_changed(clock, rate, ctx));
            }
            Action::Run(ns) => b.run_for(*ns),
            Action::Reload => {
                let state = b.parts[0].save();
                b.parts[0] = fresh();
                b.parts[0].load(&state).unwrap();
                assert_eq!(b.parts[0].save(), state);
            }
        }
    }
    b.run_to(SimTime(b.now.0 + 1_000_000_000));
}

proptest! {
    #[test]
    fn asclin(actions in proptest::collection::vec(action(), 0..80), mode in 1u32..4) {
        let mut b = Bench::default();
        b.add(Asclin::new(), &[(Clock::AsclinFast, 200_000_000)]);
        b.wire(&[(0, "TX")], &[(0, "RXA")]);
        // A working configuration to start from.
        let setup = [
            (0x00, 0), (0x14, 3 << 24 | 3 << 16), (0x20, 1 << 16 | 10), (0x0C, 1 << 6 | 2),
            (0x10, 1 << 6 | 2), (0x28, 3 << 25), (0x2C, 13), (0x1C, 7),
            (0x18, mode << 16 | 1 << 12 | 1 << 9), (0x4C, 2),
        ];
        setup.iter().for_each(|(o, v)| b.w(0, *o, *v));
        run(&mut b, Clock::AsclinFast, &actions, || Box::new(Asclin::new()));
    }

    #[test]
    fn qspi(actions in proptest::collection::vec(action(), 0..80), slave: bool) {
        let mut b = Bench::default();
        b.add(Qspi::new(), &[(Clock::Qspi, 200_000_000)]);
        b.wire(&[(0, "MTSR")], &[(0, "MRSTA")]);
        b.w(0, 0x00, 0);
        b.w(0, 0x04, 1 << 12);
        (0..8).for_each(|n| b.w(0, 0x20 + 4 * n, 1 << 12 | 1 << 10 | 1));
        b.w(0, 0x10, 1 << 24 | u32::from(slave) << 26);
        run(&mut b, Clock::Qspi, &actions, || Box::new(Qspi::new()));
    }

    #[test]
    fn i2c(actions in proptest::collection::vec(action(), 0..80), fifocfg in 0u32..0x3000) {
        let mut b = Bench::default();
        b.add(I2c::new(), &[(Clock::I2c, 100_000_000)]);
        b.wire(&[(0, "SCL")], &[(0, "SCLA")]);
        b.wire(&[(0, "SDA")], &[(0, "SDAA")]);
        let setup = [
            (0x1_0000, 0), (0x00, 1 << 8), (0x20, 1 << 19), (0x28, 3 << 16),
            (0x18, 1 << 16 | 6), (0x70, 0x78), (0x60, 0xF), (0x10, 1), (0x2C, 5), (0x34, 20),
        ];
        setup.iter().for_each(|(o, v)| b.w(0, *o, *v));
        drop(b.try_write(0, 0x28, 3 << 16 | fifocfg));
        (0..3).for_each(|_| drop(b.try_write(0, 0x8000, 0x5AA1)));
        run(&mut b, Clock::I2c, &actions, || Box::new(I2c::new()));
    }
}
