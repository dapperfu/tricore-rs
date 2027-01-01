//! Fast compare channels: 10-bit comparison, hysteresis, boundary flag and ramp.
//!
//! Conventions, where no local source gives the behavior:
//! - An input at the upper threshold is above, one between the thresholds keeps the last result.
//! - A trigger edge starts one comparison, unless RUNRAMP uses it to start or stop the ramp.
//! - The gate is the selected trigger input after XTPOL, because there is no gate selection.
//! - The ramp counter moves by one each `(FCRSTEP + 1) * 8` cycles of fADC.
//! - Reading FCBFL clears VF, as with the result registers.
use crate::{
    Evadc,
    bits::{Lanes, bit, field, flag},
    engine::convert,
    names,
    queue::edge_matches,
    timing::{Countdown, fast_phases},
};
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_nets::Drive;
use sim_periph::{Ctx, Effect, Token};

const WAKE: u64 = 3_000_000;

/// Events of fast compare channel `n`.
pub const COMPARE: u32 = 0;
pub const INTERVAL: u32 = 1;
pub const RAMP: u32 = 2;
pub const AWAKE: u32 = 3;
const TOKENS: u32 = 64;
pub const fn fast_token(n: usize, event: u32) -> Token {
    Token(TOKENS + n as u32 * 4 + event)
}
/// The channel and event of a token.
pub fn fast_event(token: Token) -> Option<(usize, u32)> {
    let t = token.0.checked_sub(TOKENS)?;
    Some(((t / 4) as usize, t % 4))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comparison {
    pub clock: Countdown,
    convert: u64,
    code: Option<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ramp {
    count: u32,
    pub clock: Countdown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fast {
    pub pin: Option<i64>,
    pub triggers: u16,
    /// FCCTRL, FCM, FCRAMP0, FCRAMP1, FCBFL and FCHYST without their status bits.
    control: u32,
    mode: u32,
    ramp_start: u32,
    ramp_stop: u32,
    flag_control: u32,
    hysteresis: u32,
    above: bool,
    valid: bool,
    boundary: bool,
    awake: Option<SimTime>,
    pub comparison: Option<Comparison>,
    pub interval: Option<Countdown>,
    pub ramp: Option<Ramp>,
    /// Level of the boundary flag output as last reported.
    output: Option<bool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FastReg {
    Control,
    Mode,
    RampStart,
    RampStop,
    Flag,
    Hysteresis,
}

impl FastReg {
    pub fn at(offset: u32) -> Option<Self> {
        Some(match offset {
            0x00 => FastReg::Control,
            0x04 => FastReg::Mode,
            0x08 => FastReg::RampStart,
            0x0C => FastReg::RampStop,
            0x20 => FastReg::Flag,
            0x24 => FastReg::Hysteresis,
            _ => return None,
        })
    }
}

impl Fast {
    pub fn reset(&mut self) {
        *self = Fast {
            pin: self.pin,
            triggers: self.triggers,
            ..Fast::default()
        };
    }
    fn gate(&self) -> bool {
        bit(self.triggers.into(), field(self.control, 16, 4)) != bit(self.control, 23)
    }
    fn reference(&self) -> u32 {
        field(self.mode, 22, 10)
    }
    /// The boundary flag output has the level that was last reported.
    pub fn reported(&self) -> bool {
        self.output == Some(self.level())
    }
    /// The boundary flag after gate lock and inversion.
    fn level(&self) -> bool {
        let locked = field(self.control, 24, 2) == 2 && !self.gate();
        let flag = if locked {
            bit(self.flag_control, 17)
        } else {
            self.boundary
        };
        flag != bit(self.flag_control, 8)
    }
    pub fn read(&self, reg: FastReg) -> u32 {
        match reg {
            FastReg::Control => {
                self.control | flag(bit(self.triggers.into(), field(self.control, 16, 4)), 20)
            }
            FastReg::Mode => self.mode,
            FastReg::RampStart => self.ramp_start,
            FastReg::RampStop => self.ramp_stop,
            FastReg::Flag => {
                self.flag_control
                    | flag(self.boundary, 0)
                    | flag(self.above, 28)
                    | flag(self.valid, 31)
            }
            FastReg::Hysteresis => self.hysteresis,
        }
    }
    /// The effect of a read of FCBFL. Returns whether it cleared VF.
    pub fn take_valid(&mut self) -> bool {
        std::mem::take(&mut self.valid)
    }
}

impl Evadc {
    pub(crate) fn write_fast(&mut self, n: usize, reg: FastReg, w: Lanes, ctx: &mut Ctx) {
        let Some(f) = self.state.fast.get_mut(n) else {
            return;
        };
        let mut reference_written = false;
        match reg {
            FastReg::Control => {
                f.control = w.merge_if(f.control, 0x7FFF, 15);
                f.control = w.merge_if(f.control, 0x7FEF_0000, 31);
            }
            FastReg::Mode => {
                let before = f.mode;
                f.mode = w.merge_if(f.mode, 0x001F_FFFF, 21);
                // FCREF has no write control, but belongs to the hardware unless AUE is 0.
                if field(f.mode, 18, 2) == 0 {
                    f.mode = w.merge(f.mode, 0xFFC0_0000);
                    reference_written = w.touches(0xFFC0_0000);
                }
                if !bit(before, 5) && bit(f.mode, 5) {
                    f.awake = ctx.now().after(WAKE).ok();
                    if let Some(at) = f.awake {
                        ctx.schedule(at, fast_token(n, AWAKE));
                    }
                }
                if !bit(f.mode, 5) {
                    f.comparison = None;
                    f.awake = None;
                }
                if field(f.mode, 2, 2) == 0 {
                    f.ramp = None;
                }
            }
            FastReg::RampStart => {
                f.ramp_start = w.merge(f.ramp_start, 0x3FF);
                f.ramp_start = w.merge_if(f.ramp_start, 0x00FF_0000, 31);
            }
            FastReg::RampStop => f.ramp_stop = w.merge(f.ramp_stop, 0x3FF),
            FastReg::Flag => {
                f.flag_control = w.merge(f.flag_control, 0x0F03_0110);
                match field(w.ones(), 12, 2) {
                    1 => f.boundary = false,
                    2 => f.boundary = true,
                    3 => f.boundary = !f.boundary,
                    _ => {}
                }
            }
            FastReg::Hysteresis => f.hysteresis = w.merge(f.hysteresis, 0x0FFC_0FFC),
        }
        let run = field(f.mode, 2, 2);
        if matches!(reg, FastReg::RampStart | FastReg::RampStop) && run & 1 != 0 {
            self.start_ramp(n, ctx);
        }
        if reference_written {
            self.reference_event(n, ctx);
        }
        self.follow_gate(n, ctx);
        self.compare_if_running(n, ctx);
        self.report_flag(n, ctx);
    }

    /// Starts a comparison and its interval, if RUNCOMP asks for one and none is active.
    pub(crate) fn compare_if_running(&mut self, n: usize, ctx: &mut Ctx) {
        let rate = self.rate();
        let Some(f) = self.state.fast.get_mut(n) else {
            return;
        };
        if field(f.mode, 0, 2) != 1 {
            f.interval = None;
            return;
        }
        if f.interval.is_none() && f.comparison.is_none() && self.start_comparison(n, ctx) {
            let f = &mut self.state.fast[n];
            let mut clock = Countdown::new(16 * u64::from(field(f.mode, 8, 8) + 1));
            if let Some(at) = clock.run(ctx.now(), rate) {
                ctx.schedule(at, fast_token(n, INTERVAL));
            }
            f.interval = Some(clock);
        }
    }
    fn start_comparison(&mut self, n: usize, ctx: &mut Ctx) -> bool {
        let rate = self.rate();
        let halted = self.state.suspended() || rate.is_none();
        let f = &mut self.state.fast[n];
        let awake = bit(f.mode, 5) && f.awake.is_some_and(|at| at <= ctx.now());
        if halted || !awake || f.comparison.is_some() {
            return false;
        }
        let phases = fast_phases(field(f.control, 10, 5), field(f.control, 0, 5));
        let mut clock = Countdown::new(phases.sample);
        if let Some(at) = clock.run(ctx.now(), rate) {
            ctx.schedule(at, fast_token(n, COMPARE));
        }
        f.comparison = Some(Comparison {
            clock,
            convert: phases.convert,
            code: None,
        });
        true
    }

    pub(crate) fn fast_timer(&mut self, n: usize, event: u32, ctx: &mut Ctx) {
        if n >= self.state.fast.len() {
            return;
        }
        match event {
            COMPARE => self.comparison_event(n, ctx),
            INTERVAL => self.state.fast[n].interval = None,
            RAMP => self.step_ramp(n, ctx),
            _ => {}
        }
        self.compare_if_running(n, ctx);
        self.report_flag(n, ctx);
    }
    fn comparison_event(&mut self, n: usize, ctx: &mut Ctx) {
        let rate = self.rate();
        let reference = self.config.reference;
        let f = &mut self.state.fast[n];
        let Some(mut c) = f.comparison.take() else {
            return;
        };
        let Some(code) = c.code else {
            if f.pin.is_none() {
                self.state.floating.insert(names::fast_input(n as u8).0);
            }
            c.code = Some(convert(f.pin.unwrap_or(0), reference) >> 2);
            c.clock = Countdown::new(c.convert);
            if let Some(at) = c.clock.run(ctx.now(), rate) {
                ctx.schedule(at, fast_token(n, COMPARE));
            }
            f.comparison = Some(c);
            return;
        };
        let code = u32::from(code);
        let upper = f.reference() + field(f.hysteresis, 18, 10);
        let lower = f.reference().saturating_sub(field(f.hysteresis, 2, 10));
        let before = f.above;
        f.above = code >= upper || (before && code >= lower);
        f.valid = true;
        if bit(f.flag_control, 16) {
            f.boundary = f.above != bit(f.flag_control, 4);
        }
        let switched = match field(f.control, 8, 2) {
            1 => !before && f.above,
            2 => before && !f.above,
            3 => before != f.above,
            _ => false,
        };
        if switched || field(f.mode, 16, 2) == 3 {
            self.service(names::fast_request(n as u8), ctx);
        }
    }

    fn start_ramp(&mut self, n: usize, ctx: &mut Ctx) {
        let count = field(self.state.fast[n].ramp_start, 0, 10);
        self.ramp_to(n, count, ctx);
    }
    fn step_ramp(&mut self, n: usize, ctx: &mut Ctx) {
        let f = &self.state.fast[n];
        if let Some(ramp) = f.ramp {
            let next = if bit(f.mode, 4) {
                ramp.count + 1
            } else {
                ramp.count.saturating_sub(1)
            };
            self.ramp_to(n, next.min(0x3FF), ctx);
        }
    }
    fn ramp_to(&mut self, n: usize, count: u32, ctx: &mut Ctx) {
        let rate = self.rate();
        let f = &mut self.state.fast[n];
        let stop = field(f.ramp_stop, 0, 10);
        let ended = if bit(f.mode, 4) {
            count >= stop
        } else {
            count <= stop
        };
        f.ramp = None;
        if !ended {
            let mut clock = Countdown::new(8 * u64::from(field(f.ramp_start, 16, 8) + 1));
            if let Some(at) = clock.run(ctx.now(), rate) {
                ctx.schedule(at, fast_token(n, RAMP));
            }
            f.ramp = Some(Ramp { count, clock });
        }
        let service = ended && field(f.mode, 16, 2) == 1;
        if field(f.mode, 18, 2) == 2 {
            self.set_reference(n, count, ctx);
        }
        if service {
            self.service(names::fast_request(n as u8), ctx);
        }
    }

    fn set_reference(&mut self, n: usize, value: u32, ctx: &mut Ctx) {
        let f = &mut self.state.fast[n];
        f.mode = f.mode & 0x003F_FFFF | (value & 0x3FF) << 22;
        self.reference_event(n, ctx);
    }
    fn reference_event(&mut self, n: usize, ctx: &mut Ctx) {
        if field(self.state.fast[n].mode, 16, 2) == 2 {
            self.service(names::fast_request(n as u8), ctx);
        }
    }
    /// The upper ten bits of result register 15 of primary group `n` go to fast compare channel
    /// `n` if AUE selects the associated converter.
    pub(crate) fn forward_reference(&mut self, n: u8, value: u16, ctx: &mut Ctx) {
        let n = usize::from(n);
        let linked = |f: &Fast| field(f.mode, 18, 2) == 3;
        if self.state.fast.get(n).is_some_and(linked) {
            self.set_reference(n, u32::from(value >> 2), ctx);
        }
    }
    /// With AUE 1 the gate selects one of two reference values.
    fn follow_gate(&mut self, n: usize, ctx: &mut Ctx) {
        let f = &self.state.fast[n];
        if field(f.mode, 18, 2) == 1 {
            let source = if f.gate() { f.ramp_start } else { f.ramp_stop };
            let value = field(source, 0, 10);
            if value != f.reference() {
                self.set_reference(n, value, ctx);
            }
        }
    }

    pub(crate) fn fast_input(&mut self, n: usize, input: u8, level: bool, ctx: &mut Ctx) {
        let Some(f) = self.state.fast.get_mut(n) else {
            return;
        };
        let before = f.gate();
        f.triggers = f.triggers & !(1 << input) | u16::from(level) << input;
        if edge_matches(field(f.control, 21, 2), before, f.gate()) {
            match field(f.mode, 2, 2) {
                2 => self.start_ramp(n, ctx),
                3 => f.ramp = None,
                _ => {
                    self.start_comparison(n, ctx);
                }
            }
        }
        self.follow_gate(n, ctx);
        self.report_flag(n, ctx);
    }

    /// Passes a change of the boundary flag output on.
    pub(crate) fn report_flag(&mut self, n: usize, ctx: &mut Ctx) {
        let f = &mut self.state.fast[n];
        let level = f.level();
        if f.output.replace(level) == Some(level) {
            return;
        }
        let number = n as u8;
        let pointer = field(f.flag_control, 24, 4) as u8;
        ctx.output(names::flag_output(number), Drive::strong(level));
        match pointer {
            0..4 => ctx.push(Effect::Trigger {
                source: names::common_boundary_flag(pointer),
                level,
            }),
            4..8 if level => self.service(names::common_request(number & 1, pointer - 4), ctx),
            _ => {}
        }
    }
}
