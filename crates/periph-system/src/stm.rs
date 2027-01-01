//! System timer: a 64-bit counter on the STM clock with two compare registers.
use crate::counter::Counter;
use crate::regs::Class::{Application as App, PowerOn as Cold};
use crate::regs::Guard::{Any, Endinit, Safety, Supervisor};
use crate::regs::{self, File, Reg, cap, field};
use crate::signal::{self, stm_sink, stm_source};
use serde::{Deserialize, Serialize};
use sim_kernel::Rate;
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError,
    Token,
};
use tricore_memory::{Access, BusError, Width};

const CLC: u32 = 0x00;
const TIM0: u32 = 0x10;
const TIM6: u32 = 0x28;
const CAP: u32 = 0x2C;
const CMP0: u32 = 0x30;
const CMP1: u32 = 0x34;
const CMCON: u32 = 0x38;
const ICR: u32 = 0x3C;
const ISCR: u32 = 0x40;
const TIM0SV: u32 = 0x50;
const CAPSV: u32 = 0x54;
const OCS: u32 = 0xE8;
const KRSTCLR: u32 = 0xEC;
const KRST1: u32 = 0xF0;
const KRST0: u32 = 0xF4;

/// Offsets from iLLD `IfxStm_reg.h`, masks from `IfxStm_regdef.h`. Access rules are those of the
/// other system modules, because the STM chapter of the family manual is not available locally.
const REGS: &[Reg] = &[
    Reg::new("CLC", CLC, 0, 0x9, Endinit, App),
    Reg::absent("ID", 0x08),
    Reg::ro("TIM0", TIM0, 0, App),
    Reg::ro("TIM1", 0x14, 0, App),
    Reg::ro("TIM2", 0x18, 0, App),
    Reg::ro("TIM3", 0x1C, 0, App),
    Reg::ro("TIM4", 0x20, 0, App),
    Reg::ro("TIM5", 0x24, 0, App),
    Reg::ro("TIM6", TIM6, 0, App),
    Reg::ro("CAP", CAP, 0, App),
    Reg::new("CMP0", CMP0, 0, u32::MAX, Any, App),
    Reg::new("CMP1", CMP1, 0, u32::MAX, Any, App),
    Reg::new("CMCON", CMCON, 0, 0x1F1F_1F1F, Any, App),
    Reg::new("ICR", ICR, 0, 0x55, Any, App),
    Reg::new("ISCR", ISCR, 0, 0, Any, App),
    Reg::ro("TIM0SV", TIM0SV, 0, App),
    Reg::ro("CAPSV", CAPSV, 0, App),
    Reg::new("OCS", OCS, 0, 0x0F00_0000, Supervisor, Cold),
    Reg::new("KRSTCLR", KRSTCLR, 0, 0, Endinit, App),
    Reg::new("KRST1", KRST1, 0, 1, Endinit, App),
    Reg::new("KRST0", KRST0, 0, 1, Endinit, App),
    Reg::new("ACCEN1", 0xF8, 0, 0, Safety, App),
    Reg::new("ACCEN0", 0xFC, u32::MAX, u32::MAX, Safety, App),
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct State {
    regs: Vec<u32>,
    counter: Counter,
    rate: Option<Rate>,
    frozen: bool,
    /// An application reset leaves the timer alone.
    keep: bool,
}

/// One STM instance. Lines: `SR0` and `SR1`. Triggers: [`crate::signal::stm_source`].
pub struct Stm {
    file: File,
    st: State,
}

impl Default for Stm {
    fn default() -> Self {
        Self::new()
    }
}

impl Stm {
    pub fn new() -> Self {
        Stm {
            file: File::new("STM", REGS.to_vec()),
            st: State {
                regs: Vec::new(),
                counter: Counter::default(),
                rate: None,
                frozen: false,
                keep: false,
            },
        }
    }

    /// Input clocks from `count` to the next start of a match of compare register `n`. The low
    /// MSIZE + 1 bits of CMP are compared with the timer bits from MSTART on.
    fn distance(&self, n: u32, count: u64) -> u64 {
        let c = self.file.get(CMCON) >> (16 * n);
        let (size, start) = (field(c, 0, 5), field(c, 8, 5));
        let period = 1u64 << (size + start + 1);
        let value = u64::from(self.file.get(CMP0 + 4 * n)) << start & (period - 1);
        match value.wrapping_sub(count) & (period - 1) {
            0 => period,
            d => d,
        }
    }
    fn matches(&self, n: u32, count: u64) -> bool {
        let c = self.file.get(CMCON) >> (16 * n);
        let (size, start) = (field(c, 0, 5), field(c, 8, 5));
        let mask = (2u64 << size) - 1;
        (count >> start) & mask == u64::from(self.file.get(CMP0 + 4 * n)) & mask
    }

    /// A match that changes nothing needs no event: the flag is set and the interrupt is off.
    fn schedule(&self, n: u32, ctx: &mut Ctx) {
        let icr = self.file.get(ICR) >> (4 * n);
        let needed = icr & 1 != 0 || icr & 2 == 0;
        let distance = self.distance(n, self.st.counter.count(ctx.now()));
        let at = self.st.counter.after(ctx.now(), distance);
        match at.filter(|_| needed) {
            Some(at) => ctx.schedule(at, Token(n)),
            None => ctx.cancel(Token(n)),
        }
    }

    fn request(&self, n: u32, ctx: &mut Ctx) {
        let icr = self.file.get(ICR) >> (4 * n);
        if icr & 1 == 0 {
            return;
        }
        let (line, source) = match icr & 4 {
            0 => (0, stm_source::STMIR0),
            _ => (1, stm_source::STMIR1),
        };
        ctx.service(IrqLine(line));
        signal::pulse(source, ctx);
    }
    fn set_flag(&mut self, n: u32, ctx: &mut Ctx) {
        let flag = 2 << (4 * n);
        self.file.set_bits(ICR, flag, flag);
        self.request(n, ctx);
    }

    fn update_clock(&mut self, ctx: &mut Ctx) {
        let suspended = self.st.frozen && field(self.file.get(OCS), 24, 4) != 0;
        let off = self.file.get(CLC) & 1 != 0;
        let rate = self.st.rate.filter(|_| !suspended && !off);
        self.st.counter.set_rate(ctx.now(), rate);
        self.schedule(0, ctx);
        self.schedule(1, ctx);
    }

    fn timer(&self, off: u32, count: u64) -> Option<u32> {
        let shift = match off {
            TIM6 => 32,
            TIM0..TIM6 => off - TIM0,
            TIM0SV => 0,
            _ => return None,
        };
        Some((count >> shift) as u32)
    }

    fn restart(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        self.file.reset(kind);
        self.st.counter.restart(ctx.now(), 0);
        self.update_clock(ctx);
    }

    fn write_checked(&mut self, w: &regs::Write, ctx: &mut Ctx) {
        let off = w.reg.off;
        let old = self.file.get(off);
        match off {
            CLC => {
                let value = w.merged | (w.merged & 1) << 1;
                self.file.put(off, value);
                if (old ^ value) & 1 != 0 {
                    self.update_clock(ctx);
                }
            }
            CMP0 | CMP1 | CMCON => {
                let count = self.st.counter.count(ctx.now());
                let before = [0, 1].map(|n| self.matches(n, count));
                self.file.put(off, w.merged);
                for (n, was) in (0..).zip(before) {
                    if !was && self.matches(n, count) {
                        self.set_flag(n, ctx);
                    }
                    self.schedule(n, ctx);
                }
            }
            ICR => {
                self.file.put(off, w.merged);
                for n in 0..2 {
                    // A flag that is already set reaches the output when it is enabled.
                    let bits = (w.merged >> (4 * n)) & 3;
                    if bits == 3 && old >> (4 * n) & 1 == 0 {
                        self.request(n, ctx);
                    }
                    self.schedule(n, ctx);
                }
            }
            ISCR => {
                for n in 0..2 {
                    match field(w.data, 2 * n, 2) {
                        1 => self.file.set_bits(ICR, 2 << (4 * n), 0),
                        2 => self.set_flag(n, ctx),
                        _ => {}
                    }
                    self.schedule(n, ctx);
                }
            }
            // SUS is writable only together with SUS_P.
            OCS if w.data & 1 << 28 != 0 => {
                self.file.put(off, w.merged);
                self.update_clock(ctx);
            }
            OCS => {}
            KRSTCLR => {
                if w.data & 1 != 0 {
                    self.file.set_bits(KRST0, 2, 0);
                }
            }
            KRST0 | KRST1 => {
                self.file.put(off, w.merged);
                if self.file.get(KRST0) & self.file.get(KRST1) & 1 != 0 {
                    self.reset(ResetKind::Module, ctx);
                }
            }
            _ => self.file.put(off, w.merged),
        }
    }
}

impl Peripheral for Stm {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        match name {
            "SR0" => Some(IrqLine(0)),
            "SR1" => Some(IrqLine(1)),
            _ => None,
        }
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Stm]
    }

    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        match kind {
            ResetKind::Application if self.st.keep => {}
            ResetKind::Module => {
                // The kernel reset spares the clock control, the debug and the access registers.
                let spared = [CLC, OCS, 0xFC].map(|off| (off, self.file.get(off)));
                self.restart(ResetKind::Application, ctx);
                for (off, value) in spared {
                    self.file.put(off, value);
                }
                self.file.put(KRST0, 2);
                self.update_clock(ctx);
            }
            _ => self.restart(kind, ctx),
        }
    }

    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        let (reg, shift) = self.file.locate(offset, width, Access::Read)?;
        let count = self.st.counter.count(ctx.now());
        let value = match self.timer(reg.off, count) {
            Some(v) => {
                // A read of a lower part keeps the upper half for a consistent 64-bit value.
                let capture = match reg.off {
                    TIM0SV => Some(CAPSV),
                    TIM6 => None,
                    _ => Some(CAP),
                };
                if let Some(c) = capture {
                    self.file.put(c, (count >> 32) as u32);
                }
                v
            }
            None => self.file.get(reg.off),
        };
        Ok(regs::part(value, shift, width))
    }

    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        let who = ctx.requester();
        let w = self.file.check_write(offset, width, data, who, |_| false)?;
        self.write_checked(&w, ctx);
        Ok(())
    }

    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        let (reg, shift) = self.file.locate(offset, width, Access::Read).ok()?;
        if self.timer(reg.off, 0).is_some() {
            return None;
        }
        Some(regs::part(self.file.get(reg.off), shift, width))
    }

    fn steady(&self, offset: u32, _width: Width) -> bool {
        let off = offset & !3;
        // The flag of a disabled compare register has an event too, so ICR is steady.
        self.timer(off, 0).is_none() && self.file.locate(off, Width::Word, Access::Read).is_ok()
    }

    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        if token.0 < 2 {
            self.set_flag(token.0, ctx);
            self.schedule(token.0, ctx);
        }
    }

    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        if clock == Clock::Stm {
            self.st.rate = rate;
            self.update_clock(ctx);
        }
    }

    fn trigger(&mut self, sink: u16, level: bool, _ctx: &mut Ctx) {
        if sink == stm_sink::KEEP {
            self.st.keep = level;
        }
    }

    fn freeze(&mut self, frozen: bool, ctx: &mut Ctx) {
        self.st.frozen = frozen;
        self.update_clock(ctx);
    }

    fn capabilities(&self) -> Vec<Capability> {
        vec![
            cap(
                "STM timer and compare",
                CapabilityStatus::Modeled,
                "iLLD IfxStm. TIM0 to TIM5 capture the upper half. Family manual not available locally.",
            ),
            cap(
                "STM kernel reset, suspend and CLC",
                CapabilityStatus::Partial,
                "A disabled module stops counting but stays readable. ID unsupported. Access enable is stored, not enforced.",
            ),
        ]
    }

    fn save(&self) -> Vec<u8> {
        let mut st = self.st.clone();
        st.regs = self.file.values().to_vec();
        regs::save(&st)
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        let mut st: State = regs::load(state)?;
        self.file.restore(std::mem::take(&mut st.regs))?;
        self.st = st;
        Ok(())
    }
}
