//! A model, its clock and a timeline of what it did.
#![allow(dead_code)]
use sim_kernel::{Rate, SimTime};
use sim_nets::{Drive, Logic};
use sim_periph::{Clock, Ctx, Effect, Peripheral, Requester, ResetKind, Token};
use std::collections::BTreeMap;
use tricore_memory::{BusErrorKind, Width};

pub const NS: u64 = 1_000;
pub const US: u64 = 1_000_000;
pub const MS: u64 = 1_000_000_000;

pub struct Bench<P> {
    pub model: P,
    pub now: u64,
    pending: BTreeMap<Token, u64>,
    /// All effects except the scheduling, with their times.
    pub log: Vec<(u64, Effect)>,
    /// Number of timed events that the model used.
    pub events: usize,
}

impl<P: Peripheral> Bench<P> {
    pub fn new(model: P, clock: Clock, hz: u64) -> Self {
        let mut b = Bench {
            model,
            now: 0,
            pending: BTreeMap::new(),
            log: Vec::new(),
            events: 0,
        };
        b.call(|m, ctx| m.reset(ResetKind::PowerOn, ctx));
        b.call(|m, ctx| m.clock_changed(clock, Rate::hz(hz), ctx));
        b.log.clear();
        b
    }
    pub fn call<R>(&mut self, f: impl FnOnce(&mut P, &mut Ctx) -> R) -> R {
        let mut ctx = Ctx::with_requester(SimTime(self.now), Requester::OPEN);
        let result = f(&mut self.model, &mut ctx);
        for effect in ctx.into_effects() {
            match effect {
                Effect::Schedule { at, token } => {
                    assert!(at.0 >= self.now, "event in the past");
                    self.pending.insert(token, at.0);
                }
                Effect::Cancel { token } => {
                    self.pending.remove(&token);
                }
                Effect::Unsupported { what } => panic!("unsupported: {what}"),
                other => self.log.push((self.now, other)),
            }
        }
        result
    }
    /// Runs all events up to and including `time`.
    pub fn run_to(&mut self, time: u64) {
        while let Some((&token, &at)) = self.pending.iter().min_by_key(|(_, at)| **at)
            && at <= time
        {
            self.pending.remove(&token);
            self.now = at;
            self.events += 1;
            self.call(|m, ctx| m.event(token, ctx));
        }
        self.now = time;
    }
    pub fn run(&mut self, duration: u64) {
        self.run_to(self.now + duration);
    }
    pub fn write(&mut self, offset: u32, data: u32) {
        self.call(|m, ctx| m.write(offset, Width::Word, data, ctx))
            .unwrap_or_else(|e| panic!("write {offset:#x}: {e:?}"));
    }
    pub fn read(&mut self, offset: u32) -> u32 {
        self.call(|m, ctx| m.read(offset, Width::Word, ctx))
            .unwrap_or_else(|e| panic!("read {offset:#x}: {e:?}"))
    }
    /// What `LDMST` and a bit field assignment of a driver do.
    pub fn modify(&mut self, offset: u32, mask: u32, bits: u32) {
        let old = self.read(offset);
        self.write(offset, old & !mask | bits);
    }
    pub fn refused(&mut self, offset: u32, data: u32) -> BusErrorKind {
        self.call(|m, ctx| m.write(offset, Width::Word, data, ctx))
            .expect_err("the write is refused")
            .kind
    }
    pub fn input(&mut self, name: &str, high: bool) {
        let port = self.model.port(name).expect("input name");
        let level = if high { Logic::High } else { Logic::Low };
        self.call(|m, ctx| m.input(port, level, ctx));
    }
    /// Level changes of an output from `since` on. A repeated level is not listed.
    pub fn edges(&self, name: &str, since: u64) -> Vec<(u64, bool)> {
        let wanted = self.model.port(name).expect("output name");
        let mut edges: Vec<(u64, bool)> = Vec::new();
        for (time, effect) in &self.log {
            if let Effect::Output { port, drive } = effect
                && *port == wanted
            {
                let level = *drive == Drive::strong(true);
                if edges.last().is_none_or(|(_, last)| *last != level) {
                    edges.push((*time, level));
                }
            }
        }
        edges.retain(|(t, _)| *t >= since);
        edges
    }
    /// Times of the service requests of a line.
    pub fn services(&self, name: &str) -> Vec<u64> {
        let wanted = self.model.irq_line(name).expect("line name");
        self.log
            .iter()
            .filter(|(_, e)| *e == Effect::Service { line: wanted })
            .map(|(t, _)| *t)
            .collect()
    }
}
