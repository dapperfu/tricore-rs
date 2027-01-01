//! Timer input module channels: input filter, measurement modes and timeout detection.
use super::cmu::{Cmu, CmuClock};
use super::tbu::Tbu;
use crate::clock::{Divider, NEVER};
use crate::regs::{Fault, bit, field};
use serde::{Deserialize, Serialize};

pub const NEWVAL: u8 = 1;
pub const ECNTOFL: u8 = 1 << 1;
pub const CNTOFL: u8 = 1 << 2;
pub const GPROFL: u8 = 1 << 3;
pub const TODET: u8 = 1 << 4;
pub const GLITCHDET: u8 = 1 << 5;
pub const FLAGS: u8 = 0x3F;

/// What a channel sees of the clocks and the time base.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub now: u64,
    pub cmu: &'a Cmu,
    pub tbu: &'a Tbu,
    /// Clock divider of cluster 0.
    pub divider: u64,
}

impl View<'_> {
    fn clock(&self, n: u32) -> Option<Divider> {
        self.cmu.clock(CmuClock::Clk(n as u8), self.divider)
    }
    fn stamp(&self, n: usize, high: bool) -> u32 {
        self.tbu.stamp(n, high, self.now, self.cmu, self.divider)
    }
}

/// A counter of clock edges that runs or stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Counter {
    value: u32,
    seen: u64,
}

impl Counter {
    /// Takes the edges since the last call, and returns them.
    fn sync(&mut self, clock: Option<Divider>, now: u64) -> u64 {
        let edges = clock.map_or(0, |c| c.edges(now));
        let passed = edges.saturating_sub(self.seen);
        self.seen = edges;
        passed
    }
    /// The tick when `more` further edges have come.
    fn after(&self, clock: Option<Divider>, more: u64) -> u64 {
        clock.map_or(NEVER, |c| c.tick_of(self.seen.saturating_add(more)))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// TPWM: period and duty cycle.
    Pwm,
    /// TPIM: sum of the active times.
    PulseIntegration,
    /// TIEM: a capture at each edge.
    Event,
    /// TIPM: a capture after CNTS + 1 edges.
    Prescaler,
}

/// One TIM channel.
///
/// Reference: TC37x appendix section 26.3.2, TIMi_CHx_CTRL; iLLD IfxGtm_Tim.h and
/// IfxGtm_Tim_In.c. The appendix refers to the family manual for the modes, the filter and the
/// timeout. It is not available locally, so these are from knowledge of the GTM specification:
/// the filter and the timeout need one clock more than the programmed value, which agrees with
/// the iLLD calculation, and the timeout starts when TOCTRL is written.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tim {
    ctrl: u32,
    gpr: [u32; 2],
    cnts: u32,
    ecnt: u16,
    /// A measurement is in progress.
    measuring: bool,
    cnt: Counter,
    /// Filter input and output.
    raw: bool,
    level: bool,
    /// FLT_RE and FLT_FE.
    filter_time: [u32; 2],
    filter: Counter,
    /// Immediate propagation: further edges are ignored until the filter time has passed.
    locked: bool,
    tduv: u32,
    timeout: Counter,
    timeout_running: bool,
}

const TIM_EN: u32 = 0;
const OSM: u32 = 4;
const TBU0_SEL: u32 = 7;
const CNTS_SEL: u32 = 12;
const DSL: u32 = 13;
const ISL: u32 = 14;
const ECNT_RESET: u32 = 15;
const FLT_EN: u32 = 16;
const FR_ECNT_OFL: u32 = 27;
const MAX: u32 = 0xFF_FFFF;

impl Tim {
    fn mode(&self) -> Mode {
        match field(self.ctrl, 1, 3) {
            1 => Mode::PulseIntegration,
            2 => Mode::Event,
            3 => Mode::Prescaler,
            _ => Mode::Pwm,
        }
    }
    fn enabled(&self) -> bool {
        bit(self.ctrl, TIM_EN)
    }
    fn clock(&self, view: View) -> Option<Divider> {
        view.clock(field(self.ctrl, 24, 3))
    }
    fn filter_clock(&self, view: View) -> Option<Divider> {
        view.clock([0, 1, 6, 7][field(self.ctrl, 17, 2) as usize])
    }
    fn timeout_clock(&self, view: View) -> Option<Divider> {
        view.clock(field(self.tduv, 28, 3))
    }
    fn counting(&self) -> bool {
        self.enabled()
            && match self.mode() {
                Mode::Pwm => self.measuring,
                Mode::PulseIntegration => self.level == bit(self.ctrl, DSL),
                Mode::Event | Mode::Prescaler => false,
            }
    }
    /// Settings for the edge that would change the filter output: programmed time, individual
    /// deglitch mode, and hold instead of counting down.
    fn filter_setting(&self, rising: bool) -> (u32, bool, bool) {
        let (time, at) = if rising {
            (self.filter_time[0], 20)
        } else {
            (self.filter_time[1], 22)
        };
        (time, bit(self.ctrl, at), bit(self.ctrl, at + 1))
    }
    /// Clock edges until the filter has something to do.
    fn filter_steps(&self) -> u64 {
        if self.locked {
            return u64::from(self.filter.value);
        }
        if !bit(self.ctrl, FLT_EN) || self.raw == self.level {
            return NEVER;
        }
        let (time, _, _) = self.filter_setting(self.raw);
        u64::from(time + 1).saturating_sub(u64::from(self.filter.value))
    }

    /// Brings the counters up to `view.now`. All that is due before is already done.
    pub fn sync(&mut self, view: View) {
        let passed = self.cnt.sync(self.clock(view), view.now);
        if self.counting() {
            self.cnt.value = self.cnt.value.saturating_add(passed as u32);
        }
        let passed = self.filter.sync(self.filter_clock(view), view.now) as u32;
        if self.locked {
            self.filter.value = self.filter.value.saturating_sub(passed);
        } else if self.raw != self.level {
            self.filter.value = self.filter.value.saturating_add(passed);
        } else {
            let (_, _, hold) = self.filter_setting(!self.level);
            if !hold {
                self.filter.value = self.filter.value.saturating_sub(passed);
            }
        }
        let passed = self.timeout.sync(self.timeout_clock(view), view.now);
        if self.timeout_running {
            self.timeout.value = self.timeout.value.saturating_add(passed as u32);
        }
    }
    /// Takes the edge counts again after a change of the clocks.
    pub fn restart(&mut self, view: View) {
        let (cnt, filter, timeout) = (
            self.clock(view),
            self.filter_clock(view),
            self.timeout_clock(view),
        );
        self.cnt.sync(cnt, view.now);
        self.filter.sync(filter, view.now);
        self.timeout.sync(timeout, view.now);
    }
    pub fn next(&self, view: View) -> u64 {
        let mut next = NEVER;
        if self.counting() {
            let more = u64::from((MAX + 1).saturating_sub(self.cnt.value));
            next = self.cnt.after(self.clock(view), more);
        }
        let steps = self.filter_steps();
        if steps != NEVER {
            next = next.min(self.filter.after(self.filter_clock(view), steps));
        }
        if self.timeout_running {
            let more = u64::from((self.tduv & MAX) + 1).saturating_sub(self.timeout.value.into());
            next = next.min(self.timeout.after(self.timeout_clock(view), more));
        }
        next
    }
    /// Does what is due at `view.now`. `pending` is the NOTIFY register. The result is the set
    /// of new flags.
    pub fn fire(&mut self, view: View, pending: u32, inputs: u32) -> u8 {
        self.sync(view);
        let mut flags = 0;
        if self.cnt.value > MAX {
            self.cnt.value = 0;
            flags |= CNTOFL;
        }
        if self.timeout_running && self.timeout.value > self.tduv & MAX {
            self.timeout_running = false;
            flags |= TODET;
        }
        if self.filter_steps() == 0 {
            self.locked = false;
            self.filter.value = 0;
            if self.raw != self.level {
                flags |= self.pass(view, pending, inputs);
            }
        }
        flags
    }
    /// The signal before the filter changes.
    pub fn input(&mut self, level: bool, view: View, pending: u32, inputs: u32) -> u8 {
        self.sync(view);
        if self.raw == level {
            return 0;
        }
        self.raw = level;
        if !bit(self.ctrl, FLT_EN) {
            return self.pass(view, pending, inputs);
        }
        if self.locked {
            return GLITCHDET;
        }
        if level == self.level {
            // The signal went back before the filter accepted it.
            return GLITCHDET;
        }
        let (_, deglitch, _) = self.filter_setting(level);
        if deglitch {
            0
        } else {
            self.pass(view, pending, inputs)
        }
    }
    /// The filter output takes the level of the filter input.
    fn pass(&mut self, view: View, pending: u32, inputs: u32) -> u8 {
        self.level = self.raw;
        if bit(self.ctrl, FLT_EN) {
            let (time, deglitch, _) = self.filter_setting(self.level);
            self.locked = !deglitch;
            self.filter.value = if deglitch { 0 } else { time + 1 };
        }
        let watched = if self.level { 1 } else { 2 };
        if field(self.ctrl, 30, 2) & watched != 0 {
            self.timeout.value = 0;
            self.timeout_running = true;
        }
        if self.enabled() {
            self.edge(view, pending, inputs)
        } else {
            0
        }
    }

    fn edge(&mut self, view: View, pending: u32, inputs: u32) -> u8 {
        let mut flags = 0;
        self.ecnt = self.ecnt.wrapping_add(1);
        let wrapped = if bit(self.ctrl, FR_ECNT_OFL) {
            self.ecnt == 0
        } else {
            self.ecnt & 0xFF == 0
        };
        if wrapped {
            flags |= ECNTOFL;
        }
        let active = self.level == bit(self.ctrl, DSL);
        let capture = match self.mode() {
            Mode::Pwm => {
                if active {
                    std::mem::replace(&mut self.measuring, true)
                } else {
                    if self.measuring {
                        self.cnts = self.shadow(view);
                        if bit(self.ctrl, ECNT_RESET) {
                            self.cnt.value = 0;
                        }
                    }
                    false
                }
            }
            Mode::PulseIntegration => {
                if active {
                    self.measuring = true;
                    false
                } else if std::mem::replace(&mut self.measuring, false) {
                    self.cnts = self.shadow(view);
                    true
                } else {
                    false
                }
            }
            Mode::Event => {
                let hit = active || bit(self.ctrl, ISL);
                if hit {
                    self.cnt.value = (self.cnt.value + 1) & MAX;
                    self.cnts = self.shadow(view);
                }
                hit
            }
            Mode::Prescaler => {
                let hit = active || bit(self.ctrl, ISL);
                let full = hit && self.cnt.value >= self.cnts & MAX;
                if hit && !full {
                    self.cnt.value += 1;
                }
                full
            }
        };
        if capture {
            self.capture(view, inputs);
            flags |= NEWVAL;
            if pending & u32::from(NEWVAL) != 0 {
                flags |= GPROFL;
            }
            if bit(self.ctrl, OSM) {
                self.ctrl &= !(1 << TIM_EN);
                self.measuring = false;
            }
        }
        if (self.mode() == Mode::Pwm && active) || (self.mode() == Mode::Prescaler && capture) {
            self.cnt.value = 0;
        }
        flags
    }
    fn shadow(&self, view: View) -> u32 {
        if bit(self.ctrl, CNTS_SEL) {
            view.stamp(0, bit(self.ctrl, TBU0_SEL))
        } else {
            self.cnt.value & MAX
        }
    }
    fn capture(&mut self, view: View, inputs: u32) {
        let edges = u32::from(self.ecnt) << 24;
        let high = bit(self.ctrl, TBU0_SEL);
        let select = |low: u32, extended: u32, own: u32| match (
            bit(self.ctrl, extended),
            field(self.ctrl, low, 2),
        ) {
            (true, 0) => u32::from(self.ecnt),
            (true, 1) => inputs,
            (false, n @ 1..=2) => view.stamp(n as usize, false),
            (false, 3) => own,
            _ => view.stamp(0, high),
        };
        self.gpr = [
            select(8, 28, self.cnts) & MAX | edges,
            select(10, 29, self.cnt.value) & MAX | edges,
        ];
    }

    pub fn ctrl(&self) -> u32 {
        self.ctrl
    }
    pub fn filter_levels(&self) -> (bool, bool) {
        (self.raw, self.level)
    }
    /// `reg` is the offset in the channel, below the interrupt registers.
    pub fn read(&self, reg: u32, view: View) -> Result<u32, Fault> {
        let mut live = self.clone();
        live.sync(view);
        Ok(match reg {
            0x00 => self.gpr[0],
            0x04 => self.gpr[1],
            0x08 => live.cnt.value & MAX,
            0x0C => u32::from(self.ecnt),
            0x10 => self.cnts & MAX | u32::from(self.ecnt) << 24,
            0x14 => live.timeout.value & MAX,
            0x18 => self.tduv,
            0x1C => self.filter_time[0],
            0x20 => self.filter_time[1],
            0x24 => self.ctrl,
            0x28 => 0,
            _ => return Err(Fault::Denied),
        })
    }
    pub fn write(&mut self, reg: u32, data: u32, view: View) -> Result<(), Fault> {
        self.sync(view);
        match reg {
            0x00..=0x0C | 0x14 => return Err(Fault::Denied),
            0x10 => self.cnts = data & MAX,
            0x18 if field(data, 24, 4) != 0 => {
                return Err(Fault::Unsupported("sliced TIM timeout counters"));
            }
            0x18 => self.tduv = data & 0x70FF_FFFF,
            0x1C => self.filter_time[0] = data & MAX,
            0x20 => self.filter_time[1] = data & MAX,
            0x24 => self.write_ctrl(data)?,
            0x28 if data != 0 => {
                return Err(Fault::Unsupported("TIM extended control (TIMi_CHx_ECTRL)"));
            }
            0x28 => {}
            _ => return Err(Fault::Denied),
        }
        self.restart(view);
        Ok(())
    }
    fn write_ctrl(&mut self, mut data: u32) -> Result<(), Fault> {
        let what = if bit(data, 5) {
            "TIM data to the ARU"
        } else if bit(data, 19) {
            "TIM external capture"
        } else if matches!(field(data, 1, 3), 4..=6) {
            "TIM modes TBCM, TGPS and TSSM"
        } else {
            ""
        };
        if !what.is_empty() {
            return Err(Fault::Unsupported(what));
        }
        // The undefined mode acts like TPWM.
        if field(data, 1, 3) == 7 {
            data &= !0xE;
        }
        let old = std::mem::replace(&mut self.ctrl, data);
        if data & !old & 1 != 0 {
            self.ecnt = 0;
            self.cnt.value = 0;
            self.gpr = [0; 2];
            self.measuring = false;
        }
        if !bit(data, FLT_EN) {
            self.locked = false;
            self.filter.value = 0;
        }
        match (field(old, 30, 2), field(data, 30, 2)) {
            (_, 0) => self.timeout_running = false,
            (0, _) => {
                self.timeout.value = 0;
                self.timeout_running = true;
            }
            _ => {}
        }
        Ok(())
    }
}
