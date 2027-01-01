//! Random use of the EVADC. Each step also runs on a copy with a loaded state, which updates
//! everything.
mod common;
use common::*;
use periph_analog::{Evadc, EvadcConfig, names};
use sim_kernel::{Rate, SimTime};
use sim_periph::{Clock, Ctx, Effect, Peripheral, ResetKind, Token};
use std::collections::BTreeMap;
use tricore_memory::Width;

const FAST: u32 = 0x3400;

struct Random(u64);
impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % u64::from(n)) as u32
    }
    fn word(&mut self) -> u32 {
        self.below(1 << 16) << 16 | self.below(1 << 16)
    }
    fn flag(&mut self) -> bool {
        self.below(2) == 1
    }
    fn pick(&mut self, all: &[u32]) -> u32 {
        all[self.below(all.len() as u32) as usize]
    }
}

/// A call of the model.
#[derive(Clone, Copy, Debug)]
enum Step {
    Write(u32, u32),
    Read(u32),
    Event(Token),
    Trigger(u16, bool),
    Volts(u16, Option<i64>),
    Clock(Option<u64>),
    Freeze(bool),
    Reset(ResetKind),
}

fn call(adc: &mut Evadc, now: u64, step: Step) -> (String, Vec<Effect>) {
    let mut ctx = Ctx::new(SimTime::from_ps(now));
    let c = &mut ctx;
    let result = match step {
        Step::Write(offset, data) => format!("{:?}", adc.write(offset, Width::Word, data, c)),
        Step::Read(offset) => format!("{:?}", adc.read(offset, Width::Word, c)),
        Step::Event(token) => format!("{:?}", adc.event(token, c)),
        Step::Trigger(sink, level) => format!("{:?}", adc.trigger(sink, level, c)),
        Step::Volts(port, v) => format!("{:?}", adc.analog_input(sim_periph::Port(port), v, c)),
        Step::Clock(hz) => {
            format!(
                "{:?}",
                adc.clock_changed(Clock::Adc, hz.and_then(Rate::hz), c)
            )
        }
        Step::Freeze(on) => format!("{:?}", adc.freeze(on, c)),
        Step::Reset(kind) => format!("{:?}", adc.reset(kind, c)),
    };
    (result, ctx.into_effects())
}

/// The groups of one synchronization group and one other, and two fast compare channels.
fn random_step(r: &mut Random) -> Step {
    let group = r.pick(&[0, 0, 1, 2, 8]);
    let q = r.below(3);
    let fast = FAST + 0x100 * r.below(2);
    let (offset, data) = match r.below(40) {
        0..=8 => {
            // Refill, source event, trigger, and rarely more.
            let options = r.pick(&[0, 0, 1 << 5, 1 << 6, 1 << 7, 3 << 5, 7 << 5, 1 << 12]);
            (g(group, qinr(q)), r.below(8) | options)
        }
        9 => (g(group, ARBCFG), r.pick(&[3, 3, 3, 3, 2, 1, 0])),
        10 => (g(group, ARBPR), 7 << 24 | r.word() & 0xBBB),
        11 => (
            g(group, qmr(q)),
            r.pick(&[1, 1, 2, 3, 5, 5, 0x105, 0x205, 0x401, 0x1_0001]),
        ),
        12 => {
            let source = r.below(3) << 6 | 1 << 15 | r.below(4) << 13;
            (
                g(group, qctrl(q)),
                source | r.pick(&[0, 1, 12, 13, 14, 15]) << 8 | 1 << 23,
            )
        }
        13 | 14 => {
            let control = r.below(4) << 8 | r.below(16) << 16 | r.below(2) << 4;
            let special = r.pick(&[0, 0, 1 << 10, 1 << 10, 1 << 20, 1 << 21]);
            (g(group, chctr(r.below(8))), control | special)
        }
        15 => {
            let mode = r.pick(&[0, 1 << 24, 1 << 25, 2 << 25, 3 << 25, 1 << 31, 3 << 16]);
            (g(group, rcr(r.below(16))), mode | r.below(2) << 31)
        }
        16 => (g(r.pick(&[1, 2]), SYNCTR), r.pick(&[0, 1, 1])),
        17 | 18 => {
            let mode = r.below(4) << 4 | r.below(8);
            (
                g(group, EMUXCTR),
                mode | r.below(8) << 20 | r.below(4) << 12 | 1 << 15,
            )
        }
        19 => (0x3F0, r.pick(&[0, 1, 2, 8]) | r.pick(&[0, 1, 2, 8]) << 4),
        20 => (GLOBCFG, r.pick(&[0, 1 << 31])),
        21 => (g(group, REVNP0), r.word() & 0x7777_7777),
        22 => (g(group, VFR), r.word() & 0xFFFF),
        23 => (0x280, r.pick(&[0, 1 << 24, 1 << 31, 1 << 16])),
        24..=26 => {
            let offset = r.pick(&[0x00, 0x04, 0x08, 0x0C, 0x20, 0x24]);
            let data = match offset {
                0x00 => r.word() | 1 << 15 | 1 << 31,
                0x04 => r.word() | 0x20_0020,
                0x20 => r.word() & 0x0F03_3110,
                _ => r.word(),
            };
            (fast + offset, data)
        }
        27 => return Step::Read(fast + 0x20),
        28..=31 => return Step::Read(g(group, res(r.below(16)))),
        32 => return Step::Read(0x300),
        33 | 34 => {
            let input = r.below(16) as u8;
            let sink = match r.below(3) {
                0 => names::group_gate(group as u8, input),
                1 => names::group_trigger(group as u8, input),
                _ => names::fast_trigger(r.below(2) as u8, input),
            };
            return Step::Trigger(sink, r.flag());
        }
        35 | 36 => {
            let volts = (r.below(6) != 0).then(|| i64::from(r.below(5000)) * 1000);
            let port = match r.below(4) {
                0 => names::fast_input(r.below(2) as u8),
                _ => names::group_input(group as u8, r.below(8) as u8),
            };
            return Step::Volts(port.0, volts);
        }
        37 if r.below(4) == 0 => {
            return Step::Clock([None, Some(160_000_000), Some(40_000_000)][r.below(3) as usize]);
        }
        37 if r.below(3) == 0 => return Step::Freeze(r.flag()),
        38 if r.below(6) == 0 => (OCS, r.pick(&[0, 1, 2]) << 24 | 1 << 28),
        38 if r.below(6) == 0 => (CLC, r.below(2)),
        38 if r.below(6) == 0 => (r.pick(&[KRST0, KRST1]), 1),
        38 if r.below(20) == 0 => return Step::Reset(ResetKind::PowerOn),
        _ => return Step::Write(CLC, 0),
    };
    Step::Write(offset, data)
}

/// Gets the model after a step, its state before the step, the time, the step and its result.
type See<'a> = &'a mut dyn FnMut(&Evadc, &[u8], u64, Step, &(String, Vec<Effect>));

/// Runs random steps and the events that follow, and gives each to `see`.
fn run(seed: u64, steps: u32, see: See<'_>) {
    let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut adc = Evadc::new(EvadcConfig::tc37x(5_000_000, 5_000_000));
    let mut pending: BTreeMap<Token, u64> = BTreeMap::new();
    let mut now = 0;
    let mut setup = vec![
        Step::Reset(ResetKind::PowerOn),
        Step::Clock(Some(160_000_000)),
        Step::Write(CLC, 0),
    ];
    for n in [0, 1, 2, 8] {
        setup.push(Step::Write(g(n, ARBPR), 7 << 24));
        setup.push(Step::Write(g(n, ANCFG), 1 << 6 | 3 << 20));
        setup.push(Step::Write(g(n, ARBCFG), 3));
        setup.extend((0..3).map(|q| Step::Write(g(n, qmr(q)), 1)));
    }
    let mut setup = setup.into_iter();
    for _ in 0..steps {
        let next = pending.iter().map(|(t, at)| (*at, *t)).min();
        let step = match (setup.next(), next) {
            (Some(step), _) => step,
            (None, Some((at, token))) if r.below(3) != 0 => {
                pending.remove(&token);
                now = at;
                Step::Event(token)
            }
            (None, next) => {
                let later = now + u64::from(r.below(100_000));
                now = next.map_or(later, |(at, _)| later.min(at));
                random_step(&mut r)
            }
        };
        let before = adc.save();
        let result = call(&mut adc, now, step);
        for effect in &result.1 {
            match effect {
                Effect::Schedule { at, token } => {
                    pending.insert(*token, at.as_ps());
                }
                Effect::Cancel { token } => {
                    pending.remove(token);
                }
                _ => {}
            }
        }
        see(&adc, &before, now, step, &result);
    }
}

/// Requirements: None
/// Plans: 32@plans/20270101_163054_faster-evadc.md
#[test]
fn a_loaded_copy_does_the_same() {
    let (mut events, mut outputs, mut services) = (0, 0, 0);
    for seed in 1..=30 {
        run(seed, 1500, &mut |adc, before, now, step, result| {
            let mut copy = Evadc::new(EvadcConfig::tc37x(5_000_000, 5_000_000));
            copy.load(before).unwrap();
            assert_eq!(&call(&mut copy, now, step), result, "{step:?}");
            assert_eq!(copy.save(), adc.save(), "{step:?}");
            events += u32::from(matches!(step, Step::Event(_)));
            for effect in &result.1 {
                outputs += u32::from(matches!(effect, Effect::Output { .. }));
                services += u32::from(matches!(effect, Effect::Service { .. }));
            }
        });
    }
    assert!(
        events > 10_000 && outputs > 2000 && services > 2000,
        "{events} {outputs} {services}"
    );
}
