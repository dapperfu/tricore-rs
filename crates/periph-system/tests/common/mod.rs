//! A small device around the system models: it applies their effects, advances the time with each
//! access, and offers the iLLD access sequences. Each test binary uses a part of it.
#![allow(dead_code)]
use periph_system::signal::{scu_source, stm_sink};
use periph_system::{Device, Pms, Scu, Stm};
use sim_kernel::{Rate, SimTime};
use sim_periph::{Clock, Ctx, Effect, Peripheral, Requester, ResetKind, Token};
use std::collections::BTreeMap;
use tricore_memory::{BusError, MasterId, Width};

/// Simulated time of one register access of a CPU.
const ACCESS_PS: u64 = 50_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Unit {
    Scu,
    Pms,
    Stm(usize),
}
pub use Unit::*;

pub struct Board {
    pub scu: Scu,
    pub pms: Pms,
    pub stm: Vec<Stm>,
    pub now: SimTime,
    /// The CPU that makes the accesses.
    pub cpu: u8,
    pub clocks: BTreeMap<Clock, Option<Rate>>,
    /// Effects that the board does not apply itself, in order.
    pub log: Vec<(Unit, Effect)>,
    queue: BTreeMap<(Unit, Token), SimTime>,
    endinit: Vec<bool>,
    safety: bool,
}

pub const OSCCON: u32 = 0x10;
pub const SYSPLLSTAT: u32 = 0x14;
pub const SYSPLLCON0: u32 = 0x18;
pub const SYSPLLCON1: u32 = 0x1C;
pub const PERPLLSTAT: u32 = 0x24;
pub const PERPLLCON0: u32 = 0x28;
pub const PERPLLCON1: u32 = 0x2C;
pub const CCUCON0: u32 = 0x30;
pub const CCUCON1: u32 = 0x34;
pub const CCUCON2: u32 = 0x40;
pub const CCUCON5: u32 = 0x4C;
pub const CCUCON6: u32 = 0x80;
pub const RSTSTAT: u32 = 0x50;
pub const RSTCON: u32 = 0x58;
pub const WDTS: u32 = 0x2A8;
pub const SEICON0: u32 = 0x2B4;
pub const EICON0: u32 = 0x29C;

pub fn wdtcpu(n: u32) -> u32 {
    0x24C + 12 * n
}
pub fn us(n: u64) -> u64 {
    n * 1_000_000
}

impl Board {
    pub fn new(device: Device) -> Self {
        let cpus = usize::from(device.cpus);
        let mut b = Board {
            pms: Pms::new(&device),
            scu: Scu::new(device),
            stm: (0..cpus).map(|_| Stm::new()).collect(),
            now: SimTime::ZERO,
            cpu: 0,
            clocks: BTreeMap::new(),
            log: Vec::new(),
            queue: BTreeMap::new(),
            endinit: vec![false; cpus],
            safety: false,
        };
        b.reset(ResetKind::PowerOn);
        // The reset announces the inactive level of each signal.
        b.log.clear();
        b
    }

    pub fn reset(&mut self, kind: ResetKind) {
        for unit in self.units() {
            self.call(unit, |p, ctx| p.reset(kind, ctx));
        }
    }
    fn units(&self) -> Vec<Unit> {
        [Pms, Scu]
            .into_iter()
            .chain((0..self.stm.len()).map(Stm))
            .collect()
    }
    fn unit(&mut self, unit: Unit) -> &mut dyn Peripheral {
        match unit {
            Scu => &mut self.scu,
            Pms => &mut self.pms,
            Stm(n) => &mut self.stm[n],
        }
    }

    pub fn call<R>(&mut self, unit: Unit, f: impl FnOnce(&mut dyn Peripheral, &mut Ctx) -> R) -> R {
        let who = Requester {
            master: MasterId(self.cpu),
            supervisor: true,
            endinit_open: self.endinit[usize::from(self.cpu)],
            safety_open: self.safety,
        };
        let mut ctx = Ctx::with_requester(self.now, who);
        let r = f(self.unit(unit), &mut ctx);
        for e in ctx.into_effects() {
            self.apply(unit, e);
        }
        r
    }

    fn apply(&mut self, unit: Unit, e: Effect) {
        match e {
            Effect::Schedule { at, token } => {
                assert!(at >= self.now, "event in the past");
                self.queue.insert((unit, token), at);
            }
            Effect::Cancel { token } => {
                self.queue.remove(&(unit, token));
            }
            Effect::ClockOutput { clock, rate } => {
                self.clocks.insert(clock, rate);
                if clock == Clock::Stm {
                    for n in 0..self.stm.len() {
                        self.call(Stm(n), |p, ctx| p.clock_changed(clock, rate, ctx));
                    }
                }
            }
            Effect::Endinit { cpu: None, open } => self.safety = open,
            Effect::Endinit { cpu: Some(n), open } => self.endinit[usize::from(n)] = open,
            Effect::Trigger { source, level }
                if unit == Scu
                    && (scu_source::STM_KEEP..scu_source::STM_KEEP + 6).contains(&source) =>
            {
                let n = usize::from(source - scu_source::STM_KEEP);
                self.call(Stm(n), |p, ctx| p.trigger(stm_sink::KEEP, level, ctx));
            }
            Effect::Unsupported { what } => panic!("unsupported: {what}"),
            other => self.log.push((unit, other)),
        }
    }

    pub fn pending(&self) -> usize {
        self.queue.len()
    }

    /// Runs all events up to a time `ps` from now.
    pub fn advance(&mut self, ps: u64) {
        let end = self.now.after(ps).unwrap();
        while let Some((&key, &at)) = self.queue.iter().min_by_key(|(k, at)| (**at, **k))
            && at <= end
        {
            self.queue.remove(&key);
            self.now = at;
            self.call(key.0, |p, ctx| p.event(key.1, ctx));
        }
        self.now = end;
    }

    pub fn try_read(&mut self, unit: Unit, off: u32) -> Result<u32, BusError> {
        self.advance(ACCESS_PS);
        self.call(unit, |p, ctx| p.read(off, Width::Word, ctx))
    }
    pub fn try_write(&mut self, unit: Unit, off: u32, data: u32) -> Result<(), BusError> {
        self.advance(ACCESS_PS);
        self.call(unit, |p, ctx| p.write(off, Width::Word, data, ctx))
    }
    #[track_caller]
    pub fn rd(&mut self, unit: Unit, off: u32) -> u32 {
        self.try_read(unit, off).unwrap()
    }
    #[track_caller]
    pub fn wr(&mut self, unit: Unit, off: u32, data: u32) {
        self.try_write(unit, off, data).unwrap();
    }
    /// A bit field assignment as the compiler makes it: read, insert, write.
    #[track_caller]
    pub fn field(&mut self, unit: Unit, off: u32, lo: u32, len: u32, value: u32) {
        let mask = ((1u32 << len) - 1) << lo;
        let old = self.rd(unit, off);
        self.wr(unit, off, (old & !mask) | value << lo);
    }
    /// A polling loop with the iteration limit of the driver.
    #[track_caller]
    pub fn poll(&mut self, limit: u32, mut done: impl FnMut(&mut Self) -> bool) {
        for _ in 0..limit {
            if done(self) {
                return;
            }
        }
        panic!("time-out of a polling loop");
    }

    pub fn mhz(&self, clock: Clock) -> f64 {
        let rate = self.clocks.get(&clock).copied().flatten();
        rate.map_or(0.0, |r| r.numerator() as f64 / r.denominator() as f64 / 1e6)
    }

    // IfxScuWdt, for a CPU watchdog or WDTS
    pub fn password(&mut self, con0: u32) -> u32 {
        (self.rd(Scu, con0) >> 2 & 0x3FFF) ^ 0x3F
    }
    fn endinit_access(&mut self, con0: u32, password: u32, endinit: u32) {
        if self.rd(Scu, con0) & 2 != 0 {
            let reload = self.rd(Scu, con0) >> 16;
            self.wr(Scu, con0, 1 | password << 2 | reload << 16);
        }
        let reload = self.rd(Scu, con0) >> 16;
        self.wr(Scu, con0, endinit | 2 | password << 2 | reload << 16);
        self.poll(1, |b| b.rd(Scu, con0) & 1 == endinit);
    }
    pub fn clear_endinit(&mut self, con0: u32, password: u32) {
        self.endinit_access(con0, password, 0);
    }
    pub fn set_endinit(&mut self, con0: u32, password: u32) {
        self.endinit_access(con0, password, 1);
    }
    /// `disableCpuWatchdog` and `enableCpuWatchdog`, and the same for safety: CON1.DR
    pub fn set_watchdog_disable(&mut self, con0: u32, password: u32, disable: u32) {
        self.clear_endinit(con0, password);
        self.field(Scu, con0 + 4, 3, 1, disable);
        self.set_endinit(con0, password);
    }
    /// `clearGlobalSafetyEndinitInline` of the start-up code writes a reload value of zero.
    pub fn clear_global_safety(&mut self, password: u32) {
        self.wr(Scu, SEICON0, password << 2);
        self.poll(1, |b| b.rd(Scu, SEICON0) & 1 == 0);
    }
    pub fn set_global_safety(&mut self, password: u32) {
        self.wr(Scu, SEICON0, password << 2 | 1);
        self.poll(1, |b| b.rd(Scu, SEICON0) & 1 == 1);
    }

    fn wait_ccu(&mut self, off: u32) {
        self.poll(0x1000, |b| b.rd(Scu, off) >> 31 == 0);
    }

    /// `IfxScuCcu_configureCcuInitialStep` for a 20 MHz crystal: 600 MHz and 640 MHz DCO.
    pub fn ccu_initial_step(&mut self) {
        let pw = self.password(WDTS);
        self.clear_endinit(WDTS, pw);
        self.wait_ccu(CCUCON0);
        let v = self.rd(Scu, CCUCON0);
        self.wr(Scu, CCUCON0, v & !(3 << 28) | 1 << 30);
        self.wait_ccu(CCUCON0);

        self.field(Scu, SYSPLLCON0, 16, 1, 0);
        self.field(Scu, PERPLLCON0, 16, 1, 0);
        self.poll(0x3000, |b| {
            b.rd(Scu, SYSPLLSTAT) & b.rd(Scu, PERPLLSTAT) & 2 != 0
        });

        let v = self.rd(Scu, OSCCON);
        self.wr(Scu, OSCCON, v & !(3 << 5) & !(0x1F << 16) | (20 - 15) << 16);

        let v = self.rd(Scu, SYSPLLCON0);
        self.wr(Scu, SYSPLLCON0, v & !0xC700_FE00 | 29 << 9 | 1 << 30);
        self.field(Scu, PERPLLCON1, 8, 3, 1);
        let v = self.rd(Scu, PERPLLCON0);
        self.wr(Scu, PERPLLCON0, v & !0x0700_FE01 | 31 << 9);

        self.field(Scu, SYSPLLCON0, 16, 1, 1);
        self.field(Scu, PERPLLCON0, 16, 1, 1);
        self.poll(0x3000, |b| {
            (b.rd(Scu, SYSPLLSTAT) | b.rd(Scu, PERPLLSTAT)) & 2 == 0
        });
        self.wait_dividers();
        self.field(Scu, SYSPLLCON1, 0, 3, 5);
        let v = self.rd(Scu, PERPLLCON1);
        self.wr(Scu, PERPLLCON1, v & !0x707 | 0x101);
        self.wait_dividers();

        self.poll(0x493E0, |b| b.rd(Scu, OSCCON) & (1 << 1 | 1 << 8) != 0);

        self.field(Scu, SYSPLLCON0, 18, 1, 1);
        self.field(Scu, PERPLLCON0, 18, 1, 1);
        self.poll(0x3000, |b| {
            b.rd(Scu, SYSPLLSTAT) & b.rd(Scu, PERPLLSTAT) & 4 != 0
        });
        self.wait_dividers();
        self.field(Scu, PERPLLCON1, 8, 3, 1);
        self.wait_dividers();

        let v = self.rd(Scu, CCUCON0);
        self.wait_ccu(CCUCON0);
        self.wr(Scu, CCUCON0, v & !(3 << 28) | 1 << 28 | 1 << 30);
        self.wait_ccu(CCUCON0);
        self.set_endinit(WDTS, pw);
    }
    fn wait_dividers(&mut self) {
        self.poll(0x6000, |b| {
            b.rd(Scu, SYSPLLSTAT) >> 5 & 1 == 1 && b.rd(Scu, PERPLLSTAT) >> 4 & 3 == 3
        });
    }

    /// `IfxScuCcu_distributeClockInline` with the default configuration for 300 MHz.
    pub fn ccu_distribute(&mut self, cpus: u32) {
        let pw = self.password(WDTS);
        self.clear_endinit(WDTS, pw);
        // STM 3, GTM 1, SRI 1, SPB 3, BBB 2, FSI 3, FSI2 1, CLKSEL 1, UP
        self.masked(CCUCON0, 0x7FFF_0FFF, 0x5723_0113);
        // MCAN 2 of fsource1, I2C 2, MSC 1 of fsource1, QSPI 1 of fsource2
        let (mask, value) = (0x3F3F_0FBF, 0x2111_0212);
        let selects = 3 << 4 | 3 << 20 | 3 << 28;
        if self.rd(Scu, CCUCON1) & selects != 0 {
            self.masked(CCUCON1, mask | selects, value & !selects);
        }
        self.masked(CCUCON1, mask, value);
        // ASCLINF 1, ASCLINS 2 of fsource1
        if self.rd(Scu, CCUCON2) & 3 << 12 != 0 {
            self.masked(CCUCON2, 0x3F0F, 0x0201);
        }
        self.masked(CCUCON2, 0x3F0F, 0x1201);
        // GETH 2, MCANH 3
        self.masked(CCUCON5, 0x4000_00FF, 0x4000_0032);
        for n in 0..cpus {
            let v = self.rd(Scu, CCUCON6 + 4 * n);
            self.wr(Scu, CCUCON6 + 4 * n, v & !0x3F);
        }
        self.set_endinit(WDTS, pw);
    }
    fn masked(&mut self, off: u32, mask: u32, value: u32) {
        let v = self.rd(Scu, off) & !mask | value;
        self.wait_ccu(off);
        self.wr(Scu, off, v);
        self.wait_ccu(off);
    }

    /// `IfxScuCcu_throttleSysPllClockInline`. Returns the CPU clock after each step.
    pub fn ccu_throttle(&mut self) -> Vec<f64> {
        let mut steps = Vec::new();
        for k2 in [3, 2, 1] {
            let pw = self.password(WDTS);
            self.clear_endinit(WDTS, pw);
            self.poll(0x6000, |b| b.rd(Scu, SYSPLLSTAT) >> 5 & 1 == 1);
            self.field(Scu, SYSPLLCON1, 0, 3, k2);
            self.set_endinit(WDTS, pw);
            // IfxScuCcu_wait(0.0001)
            let ticks = (self.mhz(Clock::Stm) * 100.0) as u32;
            let start = self.rd(Stm(0), 0x10);
            self.poll(0x1_0000, |b| {
                b.rd(Stm(0), 0x10).wrapping_sub(start) >= ticks
            });
            steps.push(self.mhz(Clock::Cpu(0)));
        }
        steps
    }

    /// `IfxScuCcu_init`
    pub fn ccu_init(&mut self, cpus: u32) {
        self.ccu_initial_step();
        self.ccu_distribute(cpus);
        self.ccu_throttle();
    }

    /// Takes the logged triggers of a unit as (source, level).
    pub fn triggers(&mut self, unit: Unit) -> Vec<(u16, bool)> {
        self.take(|u, e| match e {
            Effect::Trigger { source, level } if *u == unit => Some((*source, *level)),
            _ => None,
        })
    }
    /// Takes the logged service requests of a unit.
    pub fn services(&mut self, unit: Unit) -> Vec<u16> {
        self.take(|u, e| match e {
            Effect::Service { line } if *u == unit => Some(line.0),
            _ => None,
        })
    }
    pub fn resets(&mut self) -> Vec<ResetKind> {
        self.take(|_, e| match e {
            Effect::RequestReset { kind, .. } => Some(*kind),
            _ => None,
        })
    }
    fn take<T>(&mut self, pick: impl Fn(&Unit, &Effect) -> Option<T>) -> Vec<T> {
        let mut out = Vec::new();
        self.log.retain(|(u, e)| match pick(u, e) {
            Some(t) => {
                out.push(t);
                false
            }
            None => true,
        });
        out
    }
}
