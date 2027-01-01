//! Peripherals on wired nets with an event queue.

use sim_kernel::{Rate, SimTime};
use sim_nets::{Drive, Logic};
use sim_periph::{Clock, Ctx, Effect, Peripheral, Requester, Token};
use std::collections::BTreeMap;
use tricore_memory::{BusError, Width};

type Pin = (usize, u16);

pub struct Net {
    drivers: Vec<(Pin, Option<bool>)>,
    receivers: Vec<Pin>,
}

#[derive(Default)]
pub struct Bench {
    pub now: SimTime,
    pub parts: Vec<Box<dyn Peripheral>>,
    queue: BTreeMap<(usize, Token), SimTime>,
    nets: Vec<Net>,
    /// Time in ps, part, port and level of every output change.
    edges: Vec<(u64, usize, u16, Option<bool>)>,
    services: Vec<(u64, usize, u16)>,
    pub unsupported: Vec<String>,
    /// Handled events.
    pub events: usize,
}

impl Bench {
    pub fn add(&mut self, part: impl Peripheral + 'static, clocks: &[(Clock, u64)]) -> usize {
        self.parts.push(Box::new(part));
        let i = self.parts.len() - 1;
        for (clock, hz) in clocks {
            let rate = Rate::hz(*hz);
            self.call(i, |p, ctx| p.clock_changed(*clock, rate, ctx));
        }
        i
    }
    fn pin(&self, (part, name): (usize, &str)) -> Pin {
        (
            part,
            self.parts[part]
                .port(name)
                .unwrap_or_else(|| panic!("port {name}"))
                .0,
        )
    }
    /// A net that is low while any driver is low.
    pub fn wire(&mut self, from: &[(usize, &str)], to: &[(usize, &str)]) {
        let net = Net {
            drivers: from.iter().map(|p| (self.pin(*p), None)).collect(),
            receivers: to.iter().map(|p| self.pin(*p)).collect(),
        };
        self.nets.push(net);
    }
    pub fn call<R>(&mut self, i: usize, f: impl FnOnce(&mut dyn Peripheral, &mut Ctx) -> R) -> R {
        self.call_as(i, Requester::OPEN, f)
    }
    pub fn call_as<R>(
        &mut self,
        i: usize,
        who: Requester,
        f: impl FnOnce(&mut dyn Peripheral, &mut Ctx) -> R,
    ) -> R {
        let mut ctx = Ctx::with_requester(self.now, who);
        let result = f(self.parts[i].as_mut(), &mut ctx);
        for effect in ctx.into_effects() {
            match effect {
                Effect::Schedule { at, token } => {
                    assert!(at >= self.now, "event in the past");
                    self.queue.insert((i, token), at);
                }
                Effect::Cancel { token } => {
                    self.queue.remove(&(i, token));
                }
                Effect::Service { line } => self.services.push((self.now.0, i, line.0)),
                Effect::Unsupported { what } => self.unsupported.push(what),
                Effect::Output { port, drive } => self.output((i, port.0), drive),
                other => panic!("unexpected {other:?}"),
            }
        }
        result
    }
    fn output(&mut self, pin: Pin, drive: Drive) {
        let level = [true, false]
            .into_iter()
            .find(|l| drive == Drive::strong(*l));
        self.edges.push((self.now.0, pin.0, pin.1, level));
        let mut changes = vec![];
        for net in &mut self.nets {
            for (driver, state) in &mut net.drivers {
                if *driver == pin {
                    *state = level;
                    changes.push(net.receivers.clone());
                }
            }
        }
        for receiver in changes.into_iter().flatten() {
            let net = self
                .nets
                .iter()
                .find(|n| n.receivers.contains(&receiver))
                .unwrap();
            let levels: Vec<bool> = net.drivers.iter().filter_map(|d| d.1).collect();
            let level = if levels.is_empty() {
                Logic::HighZ
            } else {
                Logic::from_bool(levels.iter().all(|l| *l))
            };
            self.drive(receiver, level);
        }
    }
    fn drive(&mut self, (part, port): Pin, level: Logic) {
        self.call(part, |p, ctx| p.input(sim_periph::Port(port), level, ctx));
    }
    pub fn set(&mut self, part: usize, name: &str, level: bool) {
        let pin = self.pin((part, name));
        self.drive(pin, Logic::from_bool(level));
    }

    pub fn try_write(&mut self, i: usize, offset: u32, data: u32) -> Result<(), BusError> {
        self.call(i, |p, ctx| p.write(offset, Width::Word, data, ctx))
    }
    #[track_caller]
    pub fn w(&mut self, i: usize, offset: u32, data: u32) {
        self.try_write(i, offset, data).unwrap();
    }
    #[track_caller]
    pub fn r(&mut self, i: usize, offset: u32) -> u32 {
        self.call(i, |p, ctx| p.read(offset, Width::Word, ctx))
            .unwrap()
    }
    /// Read, modify, write of the bits in `mask`.
    #[track_caller]
    pub fn set_bits(&mut self, i: usize, offset: u32, mask: u32, bits: u32) {
        let old = self.r(i, offset);
        self.w(i, offset, old & !mask | bits);
    }

    fn next(&self) -> Option<(SimTime, (usize, Token))> {
        self.queue
            .iter()
            .map(|(k, at)| (*at, *k))
            .min_by_key(|(at, _)| *at)
    }
    pub fn run_to(&mut self, t: SimTime) {
        while let Some((at, key)) = self.next().filter(|(at, _)| *at <= t) {
            self.queue.remove(&key);
            self.now = at;
            self.events += 1;
            self.call(key.0, |p, ctx| p.event(key.1, ctx));
        }
        self.now = t;
    }
    pub fn run_for(&mut self, ns: u64) {
        self.run_to(SimTime(self.now.0 + ns * 1000));
    }
    /// Polls a register every 10 ns, as a driver does, for at most 100 ms.
    #[track_caller]
    pub fn wait(&mut self, i: usize, offset: u32, mask: u32) {
        let limit = self.now.0 + 100_000_000_000;
        while self.r(i, offset) & mask == 0 {
            let next = self.next().map_or(limit, |(at, _)| at.0);
            assert!(next < limit, "register {offset:#x} never shows {mask:#x}");
            self.run_to(SimTime(next));
        }
    }

    /// Level changes of an output since `from`, in ns from there.
    pub fn edges(&self, part: usize, name: &str, from: SimTime) -> Vec<(u64, bool)> {
        let pin = self.pin((part, name));
        let edges = self
            .edges
            .iter()
            .filter(|e| (e.1, e.2) == pin && e.0 >= from.0);
        edges
            .map(|e| ((e.0 - from.0) / 1000, e.3.unwrap()))
            .collect()
    }
    /// What an output drives now. `None` while it is released.
    pub fn level(&self, part: usize, name: &str) -> Option<bool> {
        let pin = self.pin((part, name));
        let mut edges = self.edges.iter().rev();
        edges.find(|e| (e.1, e.2) == pin).and_then(|e| e.3)
    }
    pub fn services(&self, part: usize, name: &str, from: SimTime) -> Vec<u64> {
        let line = self.parts[part].irq_line(name).unwrap().0;
        let all = self
            .services
            .iter()
            .filter(|s| (s.1, s.2) == (part, line) && s.0 >= from.0);
        all.map(|s| (s.0 - from.0) / 1000).collect()
    }
}
