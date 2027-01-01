//! Watchdogs and the ENDINIT protection that they control.
//!
//! The access protocol is the one that the iLLD drivers (`IfxScuWdt`) use. Reset values, the
//! clearing of error flags and the behavior after an overflow come from knowledge of the TriCore
//! watchdogs, because the family manual is not available locally.
use crate::counter::Counter;
use crate::regs::field;
use serde::{Deserialize, Serialize};
use sim_kernel::Rate;
use sim_periph::{Ctx, Token};

const ENDINIT: u32 = 1;
const LCK: u32 = 2;
/// CON1 and EICON1: IR0, DR, IR1 and, for a watchdog, TCTR.
const IR0: u32 = 1 << 2;
const DR: u32 = 1 << 3;
const IR1: u32 = 1 << 5;
const RESET_PASSWORD: u32 = 0x3C;
/// Start value of every time-out period.
const TIME_OUT: u32 = 0xFFFC;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Kind {
    /// WDTCPUn and WDTS.
    Watchdog,
    /// EICON0 and SEICON0: one password write opens, the next write closes. No normal mode.
    Global,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Done,
    /// The access was wrong. The register keeps its content and the SMU gets an alarm.
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Lock {
    kind: Kind,
    token: u32,
    endinit: bool,
    locked: bool,
    password: u32,
    reload: u32,
    /// CON1 as written, and the part in effect since ENDINIT was last set.
    requested: u32,
    active: u32,
    access_error: bool,
    overflow_error: bool,
    /// Timer value at the start of the period, and the input clocks since.
    start: u32,
    counter: Counter,
    running: bool,
}

impl Lock {
    pub fn new(kind: Kind, token: u32) -> Self {
        Lock {
            kind,
            token,
            endinit: true,
            locked: true,
            password: RESET_PASSWORD,
            reload: TIME_OUT,
            requested: 0,
            active: 0,
            access_error: false,
            overflow_error: false,
            start: TIME_OUT,
            counter: Counter::default(),
            running: false,
        }
    }

    /// `armed`: ENDINIT is clear after reset and the time-out runs, until software sets ENDINIT.
    pub fn reset(&mut self, armed: bool, ctx: &mut Ctx) {
        let counter = self.counter;
        *self = Lock {
            endinit: !armed,
            counter,
            ..Self::new(self.kind, self.token)
        };
        self.run(armed, TIME_OUT, ctx);
    }

    pub fn open(&self) -> bool {
        !self.endinit
    }
    pub fn token(&self) -> u32 {
        self.token
    }

    /// CON0. The low six password bits read inverted, so that a copy of the value is no key.
    pub fn con0(&self) -> u32 {
        let lock = if self.locked { LCK } else { 0 };
        let lock = if self.kind == Kind::Global { 0 } else { lock };
        u32::from(self.endinit) | lock | (self.password ^ 0x3F) << 2 | self.reload << 16
    }
    pub fn con1(&self) -> u32 {
        self.requested
    }
    /// The requests take effect when ENDINIT is set again.
    pub fn write_con1(&mut self, value: u32) {
        self.requested = value;
    }

    /// Takes back a request of CON1 that clears itself.
    pub fn take_request(&mut self, bit: u32) -> bool {
        let set = self.active & bit != 0;
        self.active &= !bit;
        self.requested &= !bit;
        set
    }

    pub fn status(&self, ctx: &Ctx) -> u32 {
        let time_out = self.running && !self.endinit;
        let disabled = self.active & DR != 0;
        u32::from(self.access_error)
            | u32::from(self.overflow_error) << 1
            | self.active & (IR0 | IR1)
            | u32::from(disabled) << 3
            | u32::from(time_out) << 4
            | self.timer(ctx) << 16
    }

    pub fn write_con0(&mut self, data: u32, ctx: &mut Ctx) -> Outcome {
        let ok = match self.kind {
            Kind::Watchdog => self.watchdog_access(data, ctx),
            Kind::Global => self.global_access(data, ctx),
        };
        if ok {
            Outcome::Done
        } else {
            self.access_error = true;
            Outcome::Error
        }
    }

    fn watchdog_access(&mut self, data: u32, ctx: &mut Ctx) -> bool {
        let (password, reload) = (field(data, 2, 14), data >> 16);
        if !self.locked {
            // Modify access
            if data & LCK == 0 {
                return false;
            }
            self.password = password;
            self.reload = reload;
            self.locked = true;
            self.set_endinit(data & ENDINIT != 0, ctx);
            return true;
        }
        let key = password == self.password && reload == self.reload;
        match data & (ENDINIT | LCK) {
            // Password access
            ENDINIT if key => self.locked = false,
            // Check access
            3 if key => {}
            _ => return false,
        }
        true
    }

    fn global_access(&mut self, data: u32, ctx: &mut Ctx) -> bool {
        let password = field(data, 2, 14);
        let close = data & ENDINIT != 0;
        if self.endinit {
            if password != self.password {
                return false;
            }
            if !close {
                self.set_endinit(false, ctx);
            }
        } else if close {
            self.password = password;
            self.set_endinit(true, ctx);
        }
        true
    }

    fn set_endinit(&mut self, endinit: bool, ctx: &mut Ctx) {
        self.endinit = endinit;
        if !endinit {
            self.run(true, TIME_OUT, ctx);
            return;
        }
        self.active = self.requested;
        self.access_error = false;
        self.overflow_error = false;
        let normal_mode = self.kind == Kind::Watchdog && self.active & DR == 0;
        self.run(normal_mode, self.reload, ctx);
    }

    fn run(&mut self, running: bool, start: u32, ctx: &mut Ctx) {
        self.running = running;
        self.start = start;
        self.counter.restart(ctx.now(), 0);
        self.schedule(ctx);
    }

    /// Input clocks per step of the timer.
    fn divider(&self) -> u64 {
        match self.active & (IR0 | IR1) {
            0 => 16384,
            IR0 => 256,
            _ => 64,
        }
    }

    fn timer(&self, ctx: &Ctx) -> u32 {
        if !self.running {
            return self.start;
        }
        let steps = self.counter.count(ctx.now()) / self.divider();
        (u64::from(self.start).wrapping_add(steps) & 0xFFFF) as u32
    }

    /// Schedules the overflow. After one, the timer goes on from zero and the flag stays, so
    /// another event would change nothing.
    fn schedule(&self, ctx: &mut Ctx) {
        let total = u64::from(0x1_0000 - self.start) * self.divider();
        let left = total.saturating_sub(self.counter.count(ctx.now()));
        let pending = self.running && !self.overflow_error;
        match self.counter.after(ctx.now(), left).filter(|_| pending) {
            Some(at) => ctx.schedule(at, Token(self.token)),
            None => ctx.cancel(Token(self.token)),
        }
    }

    pub fn clock_changed(&mut self, rate: Option<Rate>, ctx: &mut Ctx) {
        self.counter.set_rate(ctx.now(), rate);
        self.schedule(ctx);
    }

    pub fn overflow(&mut self) {
        self.overflow_error = true;
    }
}
