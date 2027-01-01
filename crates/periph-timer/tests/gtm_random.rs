//! Random use of the GTM. What the model keeps besides its state must never show.
mod common;
use common::{Bench, NS};
use periph_timer::{Gtm, GtmDevice};
use sim_kernel::Rate;
use sim_periph::{Clock, Effect, Peripheral, ResetKind};
use tricore_memory::Width;

/// xorshift64*
struct Random(u64);

impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32 % n
    }
    fn of<T: Copy>(&mut self, list: &[T]) -> T {
        list[self.below(list.len() as u32) as usize]
    }
}

#[derive(Clone, Copy)]
enum Step {
    Input(&'static str, bool),
    Write(u32, u32),
    Read(u32),
    Clock(u64),
    Reset,
}

const INPUTS: [&str; 10] = [
    "P02.0", "P02.1", "P02.2", "P00.0", "P00.1", "P10.1", "P10.2", "P15.0", "P20.0", "P33.4",
];

/// Writes that the drivers do, with small times, so that much happens.
fn register(r: &mut Random) -> (u32, u32) {
    let tim = 0x1000 + 0x800 * r.below(2) + 0x80 * r.below(4);
    let tom = 0x8000 + 0x40 * r.below(4);
    let tgc = 0x8000;
    match r.below(20) {
        0..=3 => {
            let mode = r.below(4) << 1 | r.below(2) << 4 | r.below(4) << 13;
            let filter = r.below(2) << 16 | r.below(16) << 20;
            let clock = r.below(2) << 24 | r.below(4) << 30;
            (tim + 0x24, 1 | mode | 0xF << 8 | filter | clock)
        }
        4 => (tim + 0x1C + 4 * r.below(2), r.below(40)),
        5 => (tim + 0x18, r.below(300)),
        6 => (tim + 0x2C, 0x3F),
        7 => (tim + 0x30, r.below(64)),
        8 => (tim + 0x38, r.below(4)),
        9 => (0x1078 + 0x800 * r.below(2), r.below(0x1_0000)),
        10 | 11 => {
            let choices = (0..8).fold(0, |v, _| v << 4 | r.below(4));
            (0x9_FD40 + 4 * r.below(3), choices)
        }
        12 => (0x40 + 4 * r.below(2), r.below(0x100) << 16 | r.below(0x100)),
        13 => (tom + 4 + 4 * r.below(4), r.below(200)),
        14 => (tom, r.below(3) << 12 | r.below(2) << 11),
        15 => (tgc + 0x48, 0xAAAA),
        16 => (tgc + 0x4C, 0xAAAA),
        17 => (tgc + 0x40, r.below(0x1_0000) << 16 | r.below(2)),
        18 => (0x300, 1 << (2 * r.below(3)) << r.below(2)),
        _ => (0x304 + 4 * r.below(2), r.below(4)),
    }
}

fn step(r: &mut Random) -> Step {
    match r.below(200) {
        0..=119 => Step::Input(r.of(&INPUTS), r.below(2) != 0),
        120..=159 => {
            let (offset, data) = register(r);
            Step::Write(offset, data)
        }
        160..=185 => Step::Read(0x1000 + 0x800 * r.below(2) + 0x80 * r.below(4) + 4 * r.below(14)),
        186..=191 => Step::Write(0x9_FD00, 0),
        192..=195 => Step::Write(0x300, 0xA),
        196 => Step::Write(0x9_FD00, 1),
        197 => Step::Clock(r.of(&[100_000_000, 200_000_000])),
        198 if r.below(4) == 0 => Step::Reset,
        _ => Step::Write(0x8000 + 0x48, 0xAAAA),
    }
}

fn apply(b: &mut Bench<Gtm>, step: Step) -> Option<u32> {
    match step {
        Step::Input(name, high) => b.input(name, high),
        Step::Write(offset, data) => {
            // A refused write is a result like any other.
            let _ = b.call(|m, ctx| m.write(offset, Width::Word, data, ctx));
        }
        Step::Read(offset) => return b.call(|m, ctx| m.read(offset, Width::Word, ctx)).ok(),
        Step::Clock(hz) => b.call(|m, ctx| m.clock_changed(Clock::Gtm, Rate::hz(hz), ctx)),
        Step::Reset => b.call(|m, ctx| m.reset(ResetKind::Module, ctx)),
    }
    None
}

/// Purpose: Compare a model in use with one that is loaded from the saved state before each step
/// and so has to derive everything again.
/// Rationale: Debug builds also compare the kept match and the inputs of the TIMs with a full
/// search at each use, and the random steps reach these checks.
/// Requirements: None
/// Plans: 31@plans/20270101_154421_faster-gtm.md
#[test]
fn a_model_in_use_equals_a_loaded_one() {
    let (mut services, mut events) = (0, 0);
    for seed in 1..=20 {
        let mut r = Random(seed);
        let new = || Bench::new(Gtm::new(GtmDevice::Tc37x), Clock::Gtm, 200_000_000);
        let (mut used, mut fresh) = (new(), new());
        for b in [&mut used, &mut fresh] {
            b.write(0x9_FD00, 0);
            b.write(0x300, 0xA);
        }
        for n in 0..1_500 {
            fresh.model.load(&used.model.save()).unwrap();
            let time = used.now + r.of(&[0, 1, 5, 17, 90, 700]) * 5 * NS;
            let step = step(&mut r);
            let results = [&mut used, &mut fresh].map(|b| {
                b.run_to(time);
                (apply(b, step), b.model.save())
            });
            assert!(results[0] == results[1], "seed {seed}, step {n}");
            assert_eq!(used.log, fresh.log, "seed {seed}, step {n}");
            let of = |e: &(u64, Effect)| matches!(e.1, Effect::Service { .. });
            services += used.log.iter().filter(|e| of(e)).count();
            used.log.clear();
            fresh.log.clear();
        }
        assert_eq!(used.events, fresh.events);
        events += used.events;
    }
    assert!(services > 100 && events > 500, "{services} {events}");
}
