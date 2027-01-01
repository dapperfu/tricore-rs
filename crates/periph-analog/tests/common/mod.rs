//! A bench that runs the EVADC without a device: time, events, service requests and outputs.
#![allow(dead_code)]
use periph_analog::{Evadc, EvadcConfig};
use sim_kernel::{Rate, SimTime};
use sim_nets::Drive;
use sim_periph::{Clock, Ctx, Effect, Peripheral, Requester, ResetKind, Token};
use std::collections::BTreeMap;
use tricore_memory::{BusError, Width};

pub const US: u64 = 1_000_000;
pub const VF: u32 = 1 << 31;

// Offsets, IfxEvadc_regdef.h.
pub const CLC: u32 = 0x00;
pub const OCS: u32 = 0x28;
pub const KRSTCLR: u32 = 0x2C;
pub const KRST1: u32 = 0x30;
pub const KRST0: u32 = 0x34;
pub const ACCEN0: u32 = 0x3C;
pub const GLOBCFG: u32 = 0x80;
pub const ACCPROT0: u32 = 0x88;
pub const ACCPROT1: u32 = 0x8C;
pub const ACCPROT2: u32 = 0x90;
pub const ARBCFG: u32 = 0x80;
pub const ARBPR: u32 = 0x84;
pub const ANCFG: u32 = 0x88;
pub const ICLASS0: u32 = 0xA0;
pub const ALIAS: u32 = 0xB0;
pub const BOUND: u32 = 0xB8;
pub const SYNCTR: u32 = 0xC0;
pub const CEFLAG: u32 = 0x180;
pub const REFLAG: u32 = 0x184;
pub const SEFLAG: u32 = 0x188;
pub const CEFCLR: u32 = 0x190;
pub const CEVNP0: u32 = 0x1A0;
pub const REVNP0: u32 = 0x1B0;
pub const SEVNP: u32 = 0x1C0;
pub const SRACT: u32 = 0x1C8;
pub const EMUXCTR: u32 = 0x1F0;
pub const VFR: u32 = 0x1F8;
pub const fn g(group: u32, offset: u32) -> u32 {
    0x400 + group * 0x400 + offset
}
pub const fn chctr(ch: u32) -> u32 {
    0x200 + 4 * ch
}
pub const fn rcr(n: u32) -> u32 {
    0x280 + 4 * n
}
pub const fn res(n: u32) -> u32 {
    0x300 + 4 * n
}
pub const fn resd(n: u32) -> u32 {
    0x380 + 4 * n
}
pub const fn qctrl(q: u32) -> u32 {
    0x100 + 0x20 * q
}
pub const fn qmr(q: u32) -> u32 {
    0x104 + 0x20 * q
}
pub const fn qsr(q: u32) -> u32 {
    0x108 + 0x20 * q
}
pub const fn q0r(q: u32) -> u32 {
    0x10C + 0x20 * q
}
pub const fn qinr(q: u32) -> u32 {
    0x110 + 0x20 * q
}
pub const fn qbur(q: u32) -> u32 {
    0x114 + 0x20 * q
}

pub struct Bench {
    pub adc: Evadc,
    pub now: u64,
    pub pending: BTreeMap<Token, u64>,
    /// Names of raised service requests with their time in picoseconds.
    pub requests: Vec<(u64, String)>,
    pub triggers: Vec<(u16, bool)>,
    pub outputs: BTreeMap<u16, bool>,
    pub unsupported: Vec<String>,
}

fn request_names() -> Vec<String> {
    let groups = (0..12).flat_map(|g| (0..4).map(move |n| format!("G{g}SR{n}")));
    let common = (0..2).flat_map(|k| (0..4).map(move |n| format!("C{k}SR{n}")));
    let fast = (0..8).map(|n| format!("FC{n}"));
    groups.chain(common).chain(fast).collect()
}

impl Bench {
    /// After reset, with fADC at 160 MHz and VAREF and VDDM at 5 V.
    pub fn new() -> Self {
        Self::with(EvadcConfig::tc37x(5_000_000, 5_000_000))
    }
    pub fn with(config: EvadcConfig) -> Self {
        let mut b = Bench {
            adc: Evadc::new(config),
            now: 0,
            pending: BTreeMap::new(),
            requests: Vec::new(),
            triggers: Vec::new(),
            outputs: BTreeMap::new(),
            unsupported: Vec::new(),
        };
        b.call(|adc, ctx| adc.reset(ResetKind::PowerOn, ctx));
        b.clock(Some(160_000_000));
        b
    }
    /// With the module clock on and group converters on and awake.
    pub fn running(groups: &[u32]) -> Self {
        let mut b = Self::new();
        b.w(CLC, 0);
        for &n in groups {
            // No post-calibration, fADCI 40 MHz.
            b.w(g(n, ANCFG), 1 << 6 | 3 << 20);
            b.w(g(n, ARBCFG), 3);
            b.w(g(n, ARBPR), 7 << 24);
            for q in 0..3 {
                b.w(g(n, qmr(q)), 1);
            }
            for ch in 0..8 {
                b.w(g(n, chctr(ch)), ch << 16);
            }
        }
        b.run(3 * US);
        b
    }
    pub fn call<T>(&mut self, f: impl FnOnce(&mut Evadc, &mut Ctx) -> T) -> T {
        self.call_as(Requester::OPEN, f)
    }
    pub fn call_as<T>(&mut self, who: Requester, f: impl FnOnce(&mut Evadc, &mut Ctx) -> T) -> T {
        let mut ctx = Ctx::with_requester(SimTime::from_ps(self.now), who);
        let result = f(&mut self.adc, &mut ctx);
        for effect in ctx.into_effects() {
            match effect {
                Effect::Schedule { at, token } => {
                    assert!(at.as_ps() >= self.now);
                    self.pending.insert(token, at.as_ps());
                }
                Effect::Cancel { token } => {
                    self.pending.remove(&token);
                }
                Effect::Service { line } => {
                    let adc = &self.adc;
                    let name = request_names()
                        .into_iter()
                        .find(|n| adc.irq_line(n) == Some(line))
                        .expect("a named service request");
                    self.requests.push((self.now, name));
                }
                Effect::Trigger { source, level } => self.triggers.push((source, level)),
                Effect::Output { port, drive } => {
                    self.outputs.insert(port.0, drive == Drive::strong(true));
                }
                Effect::Unsupported { what } => self.unsupported.push(what),
                other => panic!("unexpected effect {other:?}"),
            }
        }
        result
    }
    pub fn clock(&mut self, hz: Option<u64>) {
        self.call(|adc, ctx| adc.clock_changed(Clock::Adc, hz.and_then(Rate::hz), ctx));
    }
    pub fn try_write(&mut self, offset: u32, width: Width, data: u32) -> Result<(), BusError> {
        self.call(|adc, ctx| adc.write(offset, width, data, ctx))
    }
    pub fn w(&mut self, offset: u32, data: u32) {
        self.try_write(offset, Width::Word, data)
            .unwrap_or_else(|e| panic!("write {offset:#x}: {e:?}"));
    }
    pub fn r(&mut self, offset: u32) -> u32 {
        self.call(|adc, ctx| adc.read(offset, Width::Word, ctx))
            .unwrap_or_else(|e| panic!("read {offset:#x}: {e:?}"))
    }
    /// A bit field assignment as the compiler makes it from `REG.B.FIELD = value`.
    pub fn b(&mut self, offset: u32, lo: u32, width: u32, value: u32) {
        let mask = ((1 << width) - 1) << lo;
        let old = self.r(offset);
        self.w(offset, old & !mask | value << lo);
    }
    fn step(&mut self, limit: u64) -> bool {
        let next = self.pending.iter().map(|(&t, &at)| (at, t)).min();
        match next {
            Some((at, token)) if at <= limit => {
                self.pending.remove(&token);
                self.now = at;
                self.call(|adc, ctx| adc.event(token, ctx));
                true
            }
            _ => false,
        }
    }
    pub fn run(&mut self, ps: u64) {
        let end = self.now + ps;
        while self.step(end) {}
        self.now = end;
    }
    /// Reads a register until `done`, going from event to event, for at most 10 ms.
    pub fn poll(&mut self, offset: u32, done: impl Fn(u32) -> bool) -> u32 {
        let limit = self.now + 10_000 * US;
        loop {
            let value = self.r(offset);
            if done(value) {
                return value;
            }
            assert!(self.step(limit), "{offset:#x} stays at {value:#x}");
        }
    }
    /// The next valid result of a group result register.
    pub fn result(&mut self, group: u32, register: u32) -> u32 {
        self.poll(g(group, res(register)), |v| v & VF != 0)
    }
    pub fn volts(&mut self, name: &str, microvolts: impl Into<Option<i64>>) {
        let port = self.adc.port(name).expect("an analog input");
        let level = microvolts.into();
        self.call(|adc, ctx| adc.analog_input(port, level, ctx));
    }
    pub fn trigger(&mut self, sink: u16, level: bool) {
        self.call(|adc, ctx| adc.trigger(sink, level, ctx));
    }
    pub fn output(&self, name: &str) -> Option<bool> {
        self.outputs.get(&self.adc.port(name)?.0).copied()
    }
    /// The names of the service requests since the last call.
    pub fn taken(&mut self) -> Vec<String> {
        self.requests.drain(..).map(|(_, name)| name).collect()
    }
}
