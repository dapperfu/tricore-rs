//! System control unit: clocks, resets, watchdogs, traps, external requests and power modes.
pub(crate) mod offset;
pub(crate) mod table;

use crate::Device;
use crate::clocks::{Clocks, Tree};
use crate::eru::{self, Inputs};
use crate::extclk::ClockOutput;
use crate::regs::{self, File, Write, cap, field};
use crate::signal::{self, scu_sink, scu_source};
use crate::watchdog::{Kind, Lock, Outcome};
use offset::*;
use serde::{Deserialize, Serialize};
use sim_nets::{Drive, Logic};
use sim_periph::{
    Capability, CapabilityStatus, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind, StateError,
    Token,
};
use tricore_memory::{Access, BusError, Width};

/// Ports of the SCU. `REQ<n><letter>` are 0 to 63 (`8 * channel + input`).
pub mod port {
    use sim_periph::Port;
    /// Emergency stop inputs.
    pub const EMGSTOPA: Port = Port(64);
    pub const EMGSTOPB: Port = Port(65);
    /// Bidirectional reset and trap pins.
    pub const ESR0: Port = Port(66);
    pub const ESR1: Port = Port(67);
    /// Clock outputs.
    pub const EXTCLK0: Port = Port(68);
    pub const EXTCLK1: Port = Port(69);
}

const DOG_TOKEN: u32 = 0x20;
/// Tokens of the clock outputs, outside those of `clocks`.
const EXTCLK_TOKEN: u32 = 0x18;
/// RSTSTAT bits of a cause. Those above bit 15 stay until RSTCON2.CLRC.
const WARM_CAUSES: u32 = 0xFFFF;
const SMU_TRAP: u32 = 1 << 3;
/// RSTSTAT.SMU
const SMU_RESET: u32 = 1 << 3;
/// WDTSCON1.CLRIRF
const CLEAR_RESET_RECORD: u32 = 1;
/// Alarm of each entry of `locks` that follows those of the CPU watchdogs.
const GLOBAL_ALARMS: [u16; 3] = [
    scu_source::ALARM_WATCHDOG_SAFETY,
    scu_source::ALARM_GLOBAL_ENDINIT,
    scu_source::ALARM_GLOBAL_SAFETY_ENDINIT,
];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct State {
    regs: Vec<u32>,
    clocks: Clocks,
    /// WDTCPU0 and up, then WDTS, EICON0 and SEICON0.
    locks: Vec<Lock>,
    inputs: Inputs,
    /// RSTSTAT bit of the reset that this module has requested.
    cause: u32,
    /// Levels of EMGSTOPA, EMGSTOPB, ESR0 and ESR1. `None` when undriven.
    pins: [Option<bool>; 4],
    emergency: bool,
    /// The emergency stop pin is enabled and active.
    stop_pin: bool,
    /// The last application reset came from the SMU, and CLRIRF has not cleared the record.
    smu_reset: bool,
    clock_outputs: [ClockOutput; 2],
}

/// Purpose: Model the SCU so that the iLLD start-up sequences end with the documented clocks.
/// Rationale: The register content is a table. Each function group is a module that works on it.
/// Assumptions: The start-up software of the boot ROM has passed before the first access.
/// Constraints: The family manual is not available, so behavior follows the iLLD drivers.
/// Requirements: None
/// Plans: 74@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: infineon-aurix-tc37x-usermanual-en.pdf, chapter 9
pub struct Scu {
    device: Device,
    file: File,
    st: State,
}

impl Scu {
    pub fn new(device: Device) -> Self {
        let file = File::new("SCU", table::registers(&device));
        let kinds = (0..device.cpus).map(|_| Kind::Watchdog).chain([
            Kind::Watchdog,
            Kind::Global,
            Kind::Global,
        ]);
        let locks = kinds.zip(DOG_TOKEN..).map(|(k, t)| Lock::new(k, t));
        let st = State {
            regs: Vec::new(),
            clocks: Clocks::default(),
            locks: locks.collect(),
            inputs: Inputs::default(),
            cause: 0,
            pins: [None; 4],
            emergency: false,
            stop_pin: false,
            smu_reset: false,
            clock_outputs: [
                ClockOutput::new(port::EXTCLK0, EXTCLK_TOKEN),
                ClockOutput::new(port::EXTCLK1, EXTCLK_TOKEN + 1),
            ],
        };
        Scu { device, file, st }
    }

    fn tree(&self) -> Tree {
        Tree {
            crystal_hz: self.device.crystal_hz,
            cpus: self.device.cpus,
            has_msc_i2c_geth: self.device.has_msc_i2c_geth,
        }
    }
    fn cpus(&self) -> usize {
        self.device.cpus.into()
    }

    /// The protection register at an offset: index in `locks`, and 0 for CON0, 1 for CON1, 2 for SR.
    fn lock_at(&self, off: u32) -> Option<(usize, u32)> {
        let n = self.cpus();
        let bases = [(EICON0, n + 1), (WDTS, n), (SEICON0, n + 2)];
        for (base, i) in bases {
            if (base..base + 12).contains(&off) {
                return Some((i, (off - base) / 4));
            }
        }
        let d = off.checked_sub(WDTCPU)?;
        let i = (d / 12) as usize;
        (i < n).then_some((i, d % 12 / 4))
    }

    fn is_open(&self, lock: usize) -> bool {
        self.st.locks.get(lock).is_some_and(Lock::open)
    }
    /// ENDINIT protection as each CPU sees it, then the safety ENDINIT.
    fn protection(&self) -> Vec<bool> {
        let n = self.cpus();
        let global = self.is_open(n + 1);
        let mut open: Vec<_> = (0..n).map(|i| self.is_open(i) || global).collect();
        open.push(self.is_open(n) || self.is_open(n + 2));
        open
    }
    fn emit_protection(&self, before: Option<&[bool]>, ctx: &mut Ctx) {
        for (i, open) in self.protection().into_iter().enumerate() {
            if before.and_then(|b| b.get(i)) != Some(&open) {
                let cpu = (i < self.cpus()).then_some(i as u8);
                ctx.push(Effect::Endinit { cpu, open });
            }
        }
    }

    fn alarm(&self, lock: usize, ctx: &mut Ctx) {
        let source = match lock.checked_sub(self.cpus()) {
            None => scu_source::ALARM_WATCHDOG + lock as u16,
            Some(i) => GLOBAL_ALARMS.get(i).copied().unwrap_or_default(),
        };
        signal::pulse(source, ctx);
        if lock <= self.cpus() {
            signal::pulse(scu_source::ALARM_ANY_WATCHDOG, ctx);
        }
    }

    fn update_clock_outputs(&mut self, ctx: &mut Ctx) {
        let rates = self.st.clocks.outputs_to_pads();
        for (output, rate) in self.st.clock_outputs.iter_mut().zip(rates) {
            output.set_rate(rate, ctx);
        }
    }

    fn update_watchdog_clock(&mut self, before: Option<sim_kernel::Rate>, ctx: &mut Ctx) {
        let now = self.st.clocks.spb();
        if now != before {
            for l in &mut self.st.locks {
                l.clock_changed(now, ctx);
            }
        }
    }

    fn value(&self, off: u32, ctx: &Ctx) -> u32 {
        match self.lock_at(off) {
            Some((i, which)) => self.st.locks.get(i).map_or(0, |l| match which {
                0 => l.con0(),
                1 => l.con1(),
                _ => l.status(ctx),
            }),
            None => self.file.get(off),
        }
    }

    /// Requests the reset that RSTCON selects for a cause. `bit` is the position in RSTSTAT and
    /// `lo` that of the RSTCON field.
    fn request_reset(&mut self, bit: u32, lo: u32, name: &str, ctx: &mut Ctx) {
        let kind = match field(self.file.get(RSTCON), lo, 2) {
            1 => ResetKind::System,
            2 => ResetKind::Application,
            _ => return,
        };
        self.st.cause = 1 << bit;
        let last = self.st.smu_reset && 1 << bit == SMU_RESET && kind == ResetKind::Application;
        let note = if last {
            ", the second in a row. The device stays in reset"
        } else {
            ""
        };
        ctx.push(Effect::RequestReset {
            kind,
            reason: format!("SCU: {name}{note}"),
        });
    }

    fn set_traps(&mut self, bits: u32, ctx: &mut Ctx) {
        let old = self.file.get(TRAPSTAT);
        self.file.put(TRAPSTAT, old | bits);
        self.request_traps(bits & !old, ctx);
    }
    /// The trap requests that CPU `n` lets through.
    fn enabled_traps(&self, n: u32) -> u32 {
        let (off, shift) = if n < 4 {
            (TRAPDIS0, 8 * n)
        } else {
            (TRAPDIS1, 8 * (n - 4))
        };
        !field(self.file.get(off), shift, 4) & 0xF
    }
    fn request_traps(&self, new: u32, ctx: &mut Ctx) {
        for n in 0..u32::from(self.device.cpus) {
            if new & self.enabled_traps(n) != 0 {
                signal::level(scu_source::NMI + n as u16, true, ctx);
            }
        }
    }
    fn clear_traps(&mut self, bits: u32, ctx: &mut Ctx) {
        let old = self.file.get(TRAPSTAT);
        self.file.put(TRAPSTAT, old & !bits);
        for n in 0..u32::from(self.device.cpus) {
            let enabled = self.enabled_traps(n);
            if old & enabled != 0 && old & !bits & enabled == 0 {
                signal::level(scu_source::NMI + n as u16, false, ctx);
            }
        }
    }

    /// Updates the emergency stop from the selected input and the two flags. Polarity, the
    /// two modes and the codes of EMSSW are from knowledge of the earlier device family.
    fn update_emergency(&mut self, ctx: &mut Ctx) {
        const EMSF: u32 = 1 << 16;
        const SEMSF: u32 = 1 << 17;
        let c = self.file.get(EMSR);
        let pin = self.st.pins[usize::from(c & 8 != 0)];
        let active = c & 4 != 0 && pin.is_some_and(|high| high == (c & 1 == 0));
        if active && !self.st.stop_pin {
            signal::pulse(scu_source::ALARM_EMERGENCY_STOP, ctx);
        }
        self.st.stop_pin = active;
        let direct = c & 2 != 0;
        if active && !direct {
            self.file.set_bits(EMSR, EMSF, EMSF);
        }
        let stop = self.file.get(EMSR) & (EMSF | SEMSF) != 0 || (active && direct);
        if stop != self.st.emergency {
            self.st.emergency = stop;
            signal::level(scu_source::EMERGENCY_STOP, stop, ctx);
        }
    }

    fn emit_kept_timers(&self, ctx: &mut Ctx) {
        let kept = self.file.get(ARSTDIS);
        for n in 0..u16::from(self.device.cpus) {
            signal::level(scu_source::STM_KEEP + n, kept & 1 << n != 0, ctx);
        }
    }

    fn drive_pins(&self, ctx: &mut Ctx) {
        let (control, out) = (self.file.get(IOCR), self.file.get(OUT));
        for (n, port) in [port::ESR0, port::ESR1].into_iter().enumerate() {
            let high = out & 1 << n != 0;
            // General-purpose output, push-pull or open-drain. A reset output is released now.
            let drive = match field(control, 4 + 8 * n as u32, 4) {
                0b1000 => Drive::strong(high),
                0b1100 if !high => Drive::strong(false),
                _ => Drive::Released,
            };
            ctx.output(port, drive);
        }
    }

    fn reset_pin(&mut self, n: u32, high: bool, ctx: &mut Ctx) {
        // ESRCFG.EDCON: 1 rising, 2 falling, 3 both
        let edges = field(self.file.get(ESRCFG0 + 4 * n), 7, 2);
        if edges & if high { 1 } else { 2 } != 0 {
            self.set_traps(1 << n, ctx);
        }
        if !high {
            let name = ["ESR0 pin", "ESR1 pin"];
            self.request_reset(n, 2 * n, name[usize::from(n == 1)], ctx);
        }
    }

    fn write_power_mode(&mut self, w: &Write, ctx: &mut Ctx) {
        let cpu = ((w.reg.off - PMCSR0) / 4) as u16;
        let (mode, status) = match w.merged & 3 {
            0 => (0, 1),
            1 => (1, 3),
            2 => return ctx.unsupported("SCU: system sleep mode"),
            _ => return ctx.unsupported("SCU: standby mode"),
        };
        let was_idle = self.file.get(w.reg.off) & 3 == 1;
        self.file.put(w.reg.off, mode | status << 8);
        if was_idle != (mode == 1) {
            signal::level(scu_source::IDLE + cpu, mode == 1, ctx);
        }
    }

    fn write_lock(&mut self, i: usize, which: u32, w: &Write, ctx: &mut Ctx) {
        let before = self.protection();
        let Some(lock) = self.st.locks.get_mut(i) else {
            return;
        };
        let was_open = lock.open();
        let outcome = match which {
            0 => lock.write_con0(w.data, ctx),
            _ => {
                lock.write_con1(w.merged & w.reg.w);
                Outcome::Done
            }
        };
        // Like the other requests of CON1, CLRIRF acts when ENDINIT is set again.
        if was_open && !lock.open() && lock.take_request(CLEAR_RESET_RECORD) {
            self.st.smu_reset = false;
        }
        if outcome == Outcome::Error {
            self.alarm(i, ctx);
        }
        self.emit_protection(Some(&before), ctx);
    }

    fn write_checked(&mut self, w: &Write, ctx: &mut Ctx) {
        let off = w.reg.off;
        if let Some((i, which)) = self.lock_at(off) {
            return self.write_lock(i, which, w, ctx);
        }
        let (tree, spb) = (self.tree(), self.st.clocks.spb());
        if self.st.clocks.write(w, tree, &mut self.file, ctx) {
            self.update_clock_outputs(ctx);
            return self.update_watchdog_clock(spb, ctx);
        }
        if eru::write(w, &mut self.file, ctx) {
            return;
        }
        match off {
            SWRSTCON if w.data & 2 != 0 => self.request_reset(4, 8, "software reset", ctx),
            RSTCON2 => {
                self.file.put(off, w.merged);
                if w.data & 2 != 0 {
                    self.file.set_bits(RSTSTAT, !WARM_CAUSES, 0);
                }
            }
            ARSTDIS => {
                self.file.put(off, w.merged);
                self.emit_kept_timers(ctx);
            }
            TRAPSET => self.set_traps(w.data & 0xF, ctx),
            TRAPCLR => self.clear_traps(w.data & 0xF, ctx),
            TRAPDIS0 | TRAPDIS1 => {
                let n = u32::from(self.device.cpus);
                let before: Vec<_> = (0..n).map(|n| self.enabled_traps(n)).collect();
                self.file.put(off, w.merged);
                let pending = self.file.get(TRAPSTAT);
                for (n, old) in (0..n).zip(before) {
                    let (was, is) = (pending & old != 0, pending & self.enabled_traps(n) != 0);
                    if was != is {
                        signal::level(scu_source::NMI + n as u16, is, ctx);
                    }
                }
            }
            EMSR => {
                self.file.put(off, w.merged);
                self.update_emergency(ctx);
            }
            EMSSW => {
                for (lo, flag) in [(24, 1 << 16), (26, 1 << 17)] {
                    match field(w.data, lo, 2) {
                        1 => self.file.set_bits(EMSR, flag, flag),
                        2 => self.file.set_bits(EMSR, flag, 0),
                        _ => {}
                    }
                }
                self.update_emergency(ctx);
            }
            SYSCON => {
                self.file.put(off, w.merged);
                signal::level(scu_source::CAPTURE_COMPARE, w.merged & 1 != 0, ctx);
            }
            IOCR | OUT => {
                self.file.put(off, w.merged);
                self.drive_pins(ctx);
            }
            OMR => {
                let (set, clear) = (field(w.data, 0, 2), field(w.data, 16, 2));
                // Setting and clearing at once toggles, as in the port modules.
                let out = self.file.get(OUT);
                self.file.put(OUT, (out & !clear) | (set & !(out & clear)));
                self.drive_pins(ctx);
            }
            OVCCON => {
                // OVCONF is writable only together with POVCONF.
                if w.data & 1 << 25 != 0 {
                    self.file.put(off, w.merged);
                }
                let cpus = w.data & self.file.get(OVCENABLE);
                if w.data & 1 << 16 != 0 && cpus != 0 {
                    ctx.unsupported("SCU: start of the data access overlay");
                }
            }
            _ if (PMCSR0..PMCSR0 + 24).contains(&off) => self.write_power_mode(w, ctx),
            _ => self.file.put(off, w.merged),
        }
    }
}

impl Peripheral for Scu {
    fn port(&self, name: &str) -> Option<Port> {
        match name {
            "EMGSTOPA" => return Some(port::EMGSTOPA),
            "EMGSTOPB" => return Some(port::EMGSTOPB),
            "ESR0" => return Some(port::ESR0),
            "ESR1" => return Some(port::ESR1),
            "EXTCLK0" => return Some(port::EXTCLK0),
            "EXTCLK1" => return Some(port::EXTCLK1),
            _ => {}
        }
        match name.strip_prefix("REQ")?.as_bytes() {
            [c @ b'0'..=b'7', i @ b'A'..=b'F'] => Some(Port(u16::from(8 * (c - b'0') + i - b'A'))),
            _ => None,
        }
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        match name.strip_prefix("ERU")?.as_bytes() {
            [n @ b'0'..=b'3'] => Some(IrqLine(u16::from(n - b'0'))),
            _ => None,
        }
    }

    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        if kind == ResetKind::Module {
            return;
        }
        let geth_off = field(self.file.get(CCUCON5), 0, 4) == 0;
        self.file.reset(kind);
        let record = match kind {
            ResetKind::PowerOn => 0,
            ResetKind::System => 1,
            _ => 2 + usize::from(geth_off),
        };
        for (off, v) in (STMEM3..).step_by(4).zip(table::START_RECORDS[record]) {
            self.file.put(off, v);
        }
        // The levels at the pins last through a reset.
        for (n, pin) in (0..).zip(&self.st.pins[2..]) {
            self.file
                .set_bits(IN, 1 << n, u32::from(*pin == Some(true)) << n);
        }
        let cause = std::mem::take(&mut self.st.cause);
        if kind != ResetKind::PowerOn {
            self.file.set_bits(RSTSTAT, WARM_CAUSES, cause);
        }
        if kind != ResetKind::Application {
            let tree = self.tree();
            self.st.clocks.reset(tree, &mut self.file, ctx);
            self.update_watchdog_clock(None, ctx);
            self.st.clock_outputs.iter_mut().for_each(|o| o.reset(ctx));
            self.update_clock_outputs(ctx);
        }
        let again = self.st.smu_reset;
        self.st.smu_reset = kind == ResetKind::Application && (again || cause == SMU_RESET);
        // After two application resets by the SMU the device stays in reset until a system or
        // power-on reset. Reference: Watchdog_1_KIT_TC375_LK, README, AURIX_code_examples
        let stuck = again && self.st.smu_reset && cause == SMU_RESET;
        let n = self.cpus();
        for (i, l) in self.st.locks.iter_mut().enumerate() {
            // CPU0 and the safety watchdog start in time-out mode, the other CPUs are halted.
            l.reset(!stuck && (i == 0 || i == n), ctx);
        }
        if stuck {
            ctx.push(Effect::CpuControl {
                cpu: 0,
                halted: true,
                start: None,
            });
        }
        self.emit_protection(None, ctx);
        self.st.emergency = false;
        signal::level(scu_source::EMERGENCY_STOP, false, ctx);
        for cpu in 0..u16::from(self.device.cpus) {
            signal::level(scu_source::NMI + cpu, false, ctx);
            signal::level(scu_source::IDLE + cpu, false, ctx);
        }
        self.update_emergency(ctx);
        let start = self.file.get(SYSCON) & 1 != 0;
        signal::level(scu_source::CAPTURE_COMPARE, start, ctx);
        self.emit_kept_timers(ctx);
        self.drive_pins(ctx);
    }

    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        let (reg, shift) = self.file.locate(offset, width, Access::Read)?;
        Ok(regs::part(self.value(reg.off, ctx), shift, width))
    }

    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        let global = self.is_open(self.cpus() + 1);
        let cpu_open = |n: u8| global || self.is_open(n.into());
        let mut w = self
            .file
            .check_write(offset, width, data, ctx.requester(), cpu_open)?;
        // The file has no content for the protection registers.
        if let Some((i, 1)) = self.lock_at(w.reg.off) {
            let shift = 8 * (offset & 3);
            let lanes = regs::part(u32::MAX, 0, width) << shift;
            let old = self.st.locks.get(i).map_or(0, Lock::con1);
            w.merged = (old & !lanes) | (w.data & lanes);
        }
        self.write_checked(&w, ctx);
        Ok(())
    }

    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        let (reg, shift) = self.file.locate(offset, width, Access::Read).ok()?;
        // The status registers of the watchdogs hold a counter, and there is no time here.
        if let Some((_, 2)) = self.lock_at(reg.off) {
            return None;
        }
        let value = self.value(reg.off, &Ctx::new(Default::default()));
        Some(regs::part(value, shift, width))
    }

    fn steady(&self, offset: u32, _width: Width) -> bool {
        !matches!(self.lock_at(offset & !3), Some((_, 2)))
    }

    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        if let Some(i) = self.st.locks.iter().position(|l| l.token() == token.0) {
            if let Some(l) = self.st.locks.get_mut(i) {
                l.overflow();
            }
            return self.alarm(i, ctx);
        }
        if let Some(output) = self
            .st
            .clock_outputs
            .iter_mut()
            .find(|o| o.token() == token)
        {
            return output.edge(ctx);
        }
        let (tree, spb) = (self.tree(), self.st.clocks.spb());
        self.st.clocks.event(token, tree, &mut self.file, ctx);
        self.update_clock_outputs(ctx);
        self.update_watchdog_clock(spb, ctx);
    }

    fn input(&mut self, port: Port, level: Logic, ctx: &mut Ctx) {
        // An input buffer gives some level to an open or unknown pin. It keeps the last one here.
        let known = level.known();
        if port.0 < 64 {
            if let Some(high) = known {
                self.st.inputs.input(port.0, high, &mut self.file, ctx);
            }
            return;
        }
        let i = usize::from(port.0 - 64);
        let Some(pin) = self.st.pins.get_mut(i) else {
            return;
        };
        let old = std::mem::replace(pin, known);
        let Some(n) = i.checked_sub(2) else {
            return self.update_emergency(ctx);
        };
        let n = n as u32;
        if let Some(high) = known {
            self.file.set_bits(IN, 1 << n, u32::from(high) << n);
            // ESR0 is input B of channel 6, ESR1 input B of channel 7.
            let request = 8 * (6 + n as u16) + 1;
            self.st.inputs.input(request, high, &mut self.file, ctx);
            if old == Some(!high) {
                self.reset_pin(n, high, ctx);
            }
        }
    }

    fn trigger(&mut self, sink: u16, level: bool, ctx: &mut Ctx) {
        if sink < 64 {
            return self.st.inputs.input(sink, level, &mut self.file, ctx);
        }
        if !level {
            return;
        }
        let cpus = u16::from(self.device.cpus);
        match sink {
            scu_sink::SMU_RESET => self.request_reset(3, 6, "SMU", ctx),
            scu_sink::SMU_NMI => self.set_traps(SMU_TRAP, ctx),
            scu_sink::SMU_EMERGENCY_STOP => {
                self.file.set_bits(EMSR, 1 << 17, 1 << 17);
                self.update_emergency(ctx);
            }
            s if (scu_sink::STM_RESET..scu_sink::STM_RESET + cpus).contains(&s) => {
                let n = u32::from(s - scu_sink::STM_RESET);
                self.request_reset(5 + n, 10 + 2 * n, "STM compare match", ctx);
            }
            s if (scu_sink::WAKE..scu_sink::WAKE + cpus).contains(&s) => {
                // REQSLP returns to run by itself. The CPU runs already and needs no signal.
                let off = PMCSR0 + 4 * u32::from(s - scu_sink::WAKE);
                self.file.put(off, 1 << 8);
            }
            _ => {}
        }
    }

    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::{Modeled, Partial, Unsupported};
        [
            ("SCU PLLs and oscillator", Partial, "TC37x data sheet tables 3-24 and 3-36. Delays and some reset values have no local source. Modulation does not change the mean rate. SYSCLK input unsupported."),
            ("SCU clock control", Modeled, "Formulas of iLLD IfxScuCcu. fMCANH, fEBU and fADAS are registers only. EXTCLK0 and EXTCLK1 make edges with a duty cycle of 50 %, which is assumed."),
            ("SCU resets", Partial, "RSTCON, RSTSTAT, SWRSTCON, ESR pins, SMU and STM requests. After a second application reset in a row by the SMU, CPU0 stays halted until a system or power-on reset. Warm power-on equals cold power-on."),
            ("SCU watchdogs and ENDINIT", Partial, "Protocol of iLLD IfxScuWdt. Automatic password, time check and unlock restriction unsupported. Reset state not verified. An overflow raises an SMU alarm only."),
            ("SCU external requests", Partial, "EICR, EIFR, FMR, PDRR, IGCR. The glitch filter (EIFILT) is unsupported."),
            ("SCU emergency stop", Partial, "Polarity, mode and EMSSW codes are not verified: family manual not available locally."),
            ("SCU traps", Modeled, "TRAPSTAT, TRAPSET, TRAPCLR, TRAPDIS0 and TRAPDIS1. ESRCFG edge codes not verified."),
            ("SCU idle mode", Partial, "PMCSR with Trigger IDLE and sink WAKE. CPUIDLSEL unsupported."),
            ("SCU sleep and standby", Unsupported, "REQSLP 2 and 3, standby entry events, load jump timers."),
            ("SCU lockstep and LBIST", Partial, "Status of a passed start-up. LCLTEST and a new LBIST are unsupported."),
            ("SCU overlay", Unsupported, "OVCENABLE and OVCCON store their bits. Starting an overlay stops the device."),
            ("SCU identification", Partial, "ID and MANID unsupported, CHIPID and STSTAT come from the device configuration."),
            ("SCU die temperature", Partial, "Constant 25 degrees Celsius, no limit interrupt."),
        ]
        .map(|(f, s, n)| cap(f, s, n))
        .into()
    }

    fn save(&self) -> Vec<u8> {
        let mut st = self.st.clone();
        st.regs = self.file.values().to_vec();
        regs::save(&st)
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        let mut st: State = regs::load(state)?;
        if st.locks.len() != self.st.locks.len() {
            return Err(StateError("SCU has other watchdogs here".into()));
        }
        self.file.restore(std::mem::take(&mut st.regs))?;
        self.st = st;
        Ok(())
    }
}
