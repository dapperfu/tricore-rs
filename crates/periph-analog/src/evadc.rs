//! The EVADC module.
use crate::{
    bits::{bit, field},
    capability,
    config::EvadcConfig,
    engine::{CALIBRATION, CONVERSION, WAKE, group_token},
    fast::{COMPARE, Fast, INTERVAL, RAMP, fast_event, fast_token},
    group::{Calibration, Group},
    names::{self, Input, PortName, Request, Sink},
    results::ResultRegister,
    timing::Countdown,
};
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use sim_nets::Drive;
use sim_periph::{Capability, Clock, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError, Token};
use std::collections::BTreeSet;
use tricore_memory::{BusError, Width};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Global {
    pub config: u32,
    pub classes: [u32; 2],
    pub bound: u32,
    pub nodes: u32,
    pub test_enable: u32,
    pub rcr: u32,
    pub result: ResultRegister,
    pub event: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct State {
    pub clc: u32,
    pub ocs: u32,
    pub accen: u32,
    /// KRST1.RST in bit 0 and KRST0.RST in bit 1.
    pub reset_requests: u32,
    pub reset_done: bool,
    pub protection: [u32; 3],
    pub emux_select: u32,
    pub global: Global,
    pub groups: Vec<Group>,
    pub fast: Vec<Fast>,
    rate: Option<Rate>,
    pub frozen: bool,
    /// Select lines of both external multiplexer interfaces as last reported.
    emux_lines: [Option<u8>; 2],
    /// Ports that were converted while nothing drove them.
    pub floating: BTreeSet<u16>,
    /// The last read took a result out.
    pub consumed: bool,
}

impl State {
    pub fn disabled(&self) -> bool {
        bit(self.clc, 0)
    }
    pub fn suspend_mode(&self) -> u32 {
        field(self.ocs, 24, 4)
    }
    /// Soft suspend: running conversions end, no new one starts.
    pub fn suspended(&self) -> bool {
        self.frozen && self.suspend_mode() > 1
    }
    /// fADC, or `None` while it does not reach the converters.
    fn rate(&self) -> Option<Rate> {
        let hard = self.frozen && self.suspend_mode() == 1;
        self.rate.filter(|_| !self.disabled() && !hard)
    }
}

/// The EVADC module of one device.
///
/// Purpose: Convert the voltages at analog pads for software that uses the iLLD driver.
/// Rationale: Each conversion is two timed events, the end of sampling and the result. Everything
/// else follows from a register access, a trigger or one of these events.
/// Assumptions: The conventions in the module documents, where the family manual would be needed.
/// Constraints: Ideal converters. No queue timer and no fast compare mode of group channels.
/// Requirements: None
/// Plans: 79@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD IfxEvadc_regdef.h, IfxEvadc.h and IfxEvadc_Adc.c
/// Reference: TC37x User's Manual appendix, chapter EVADC
/// Reference: TC37x Data Sheet V1.1, section VADC parameters
pub struct Evadc {
    pub(crate) config: EvadcConfig,
    pub(crate) state: State,
    /// Modes, multiplexer lines or boundary flags may differ from what they follow. Not saved.
    pub(crate) stale: bool,
    /// One bit for each group with a converter that is on, while nothing is stale. Not saved.
    pub(crate) active: u32,
}

impl Evadc {
    pub fn new(config: EvadcConfig) -> Self {
        let mut state = State {
            groups: config.groups.iter().map(|_| Group::default()).collect(),
            fast: (0..config.fast_compare).map(|_| Fast::default()).collect(),
            ..State::default()
        };
        initialize(&mut state, ResetKind::PowerOn);
        Evadc {
            config,
            state,
            stale: true,
            active: 0,
        }
    }
    /// Ports that were converted while nothing drove them. Their results are 0.
    pub fn floating_inputs(&self) -> Vec<Port> {
        self.state.floating.iter().map(|&p| Port(p)).collect()
    }
    pub(crate) fn rate(&self) -> Option<Rate> {
        self.state.rate()
    }

    pub(crate) fn reset_all(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        for (token, _) in timers(&mut self.state) {
            ctx.cancel(token);
        }
        initialize(&mut self.state, kind);
        self.stale = true;
        self.settle(ctx);
    }
    /// Purpose: Start what the last change allows and update the outputs.
    /// Rationale: Most calls are the two events of a conversion, which can only start another one.
    /// Constraints: Whatever changes a mode request, a multiplexer or a reset value sets `stale`.
    /// The functions that change a boundary flag report it.
    /// Requirements: None
    /// Plans: 32@plans/20270101_163054_faster-evadc.md
    pub(crate) fn settle(&mut self, ctx: &mut Ctx) {
        if self.stale {
            self.update_modes(ctx);
        }
        self.arbitrate(ctx);
        if self.stale {
            self.drive_emux(ctx);
            for n in 0..self.state.fast.len() {
                self.report_flag(n, ctx);
            }
            self.stale = false;
        }
        debug_assert!(self.is_current());
    }
    /// Whether an update of modes, multiplexer lines and boundary flags would change nothing.
    fn is_current(&self) -> bool {
        let groups = &self.state.groups;
        (0..groups.len()).all(|n| {
            groups[n].mode == self.wanted_mode(n)
                && bit(self.active, n as u32) == (groups[n].mode != 0)
        }) && (0..2).all(|n| self.state.emux_lines[n] == Some(self.emux_lines(n as u32)))
            && self.state.fast.iter().all(Fast::reported)
    }
    fn emux_lines(&self, interface: u32) -> u8 {
        let number = field(self.state.emux_select, 4 * interface, 4) as u8;
        self.index(number)
            .map_or(0, |index| self.state.groups[index].emux.lines())
    }
    fn drive_emux(&mut self, ctx: &mut Ctx) {
        for interface in 0..2_u8 {
            let lines = self.emux_lines(interface.into());
            let before = self.state.emux_lines[usize::from(interface)].replace(lines);
            for n in 0..3_u8 {
                let level = bit(lines.into(), n.into());
                if before.is_none_or(|b| bit(b.into(), n.into()) != level) {
                    ctx.output(names::emux_output(interface, n), Drive::strong(level));
                }
            }
        }
    }
    /// Applies a change that can start or stop the converter clock. Running conversions keep the
    /// cycles that are still to come.
    pub(crate) fn change_clock(&mut self, ctx: &mut Ctx, change: impl FnOnce(&mut State)) {
        let now: SimTime = ctx.now();
        let before = self.state.rate();
        change(&mut self.state);
        let after = self.state.rate();
        if before == after {
            return;
        }
        for (token, clock) in timers(&mut self.state) {
            clock.stop(now, before);
            match clock.run(now, after) {
                Some(at) => ctx.schedule(at, token),
                None => ctx.cancel(token),
            }
        }
    }
}

/// Reset values. Pins, trigger levels and the clock come from outside and stay.
fn initialize(state: &mut State, kind: ResetKind) {
    state.groups.iter_mut().for_each(Group::reset);
    state.fast.iter_mut().for_each(Fast::reset);
    let kernel = State {
        groups: std::mem::take(&mut state.groups),
        fast: std::mem::take(&mut state.fast),
        rate: state.rate,
        frozen: state.frozen,
        floating: std::mem::take(&mut state.floating),
        clc: 1,
        accen: u32::MAX,
        ..State::default()
    };
    *state = match kind {
        ResetKind::Module => State {
            clc: state.clc,
            accen: state.accen,
            ocs: state.ocs,
            ..kernel
        },
        _ => kernel,
    };
}

/// All running countdowns with their events.
fn timers(state: &mut State) -> Vec<(Token, &mut Countdown)> {
    let mut found = Vec::new();
    for (index, group) in state.groups.iter_mut().enumerate() {
        if let Some(c) = &mut group.running {
            found.push((group_token(index, CONVERSION), &mut c.clock));
        }
        if let Calibration::Running(clock) = &mut group.calibration {
            found.push((group_token(index, CALIBRATION), clock));
        }
    }
    for (n, fast) in state.fast.iter_mut().enumerate() {
        if let Some(c) = &mut fast.comparison {
            found.push((fast_token(n, COMPARE), &mut c.clock));
        }
        if let Some(clock) = &mut fast.interval {
            found.push((fast_token(n, INTERVAL), clock));
        }
        if let Some(ramp) = &mut fast.ramp {
            found.push((fast_token(n, RAMP), &mut ramp.clock));
        }
    }
    found
}

impl Peripheral for Evadc {
    fn port(&self, name: &str) -> Option<Port> {
        let fast = self.config.fast_compare;
        match PortName::parse(name)? {
            PortName::Input(Input::Group { group, channel }) => {
                let config = &self.config.groups[self.index(group)?];
                (channel < config.channels).then(|| names::group_input(group, channel))
            }
            PortName::Input(Input::Fast(n)) => (n < fast).then(|| names::fast_input(n)),
            PortName::Flag(n) => (n < fast).then(|| names::flag_output(n)),
            PortName::Emux(interface, n) => Some(names::emux_output(interface, n)),
        }
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        let request = Request::parse(name)?;
        let exists = match request {
            Request::Group(g, _) => self.index(g).is_some(),
            Request::Common(k, _) => k < 2,
            Request::Fast(n) => n < self.config.fast_compare,
        };
        exists.then(|| request.line())
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Adc]
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        self.reset_all(kind, ctx);
    }
    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        self.read_register(offset, width, ctx)
    }
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        self.write_register(offset, width, data, ctx)
    }
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        self.peek_register(offset, width)
    }
    /// All status changes come from events. Only a read that took a result out is different from
    /// the next one.
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        !self.state.consumed
    }

    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        if let Some((n, event)) = fast_event(token) {
            self.fast_timer(n, event, ctx);
        } else {
            let index = (token.0 / 4) as usize;
            if index >= self.state.groups.len() {
                return;
            }
            match token.0 % 4 {
                CONVERSION => self.conversion_event(index, ctx),
                CALIBRATION => self.calibrated(index),
                WAKE => self.woken(index, ctx),
                _ => {}
            }
        }
        self.settle(ctx);
    }
    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        if clock == Clock::Adc {
            self.change_clock(ctx, |s| s.rate = rate);
            self.resume(ctx);
        }
    }
    fn analog_input(&mut self, port: Port, microvolts: Option<i64>, _ctx: &mut Ctx) {
        match names::input(port) {
            Some(Input::Group { group, channel }) => {
                let pin = self
                    .index(group)
                    .and_then(|i| self.state.groups[i].pins.get_mut(usize::from(channel)));
                if let Some(pin) = pin {
                    *pin = microvolts;
                }
            }
            Some(Input::Fast(n)) => {
                if let Some(fast) = self.state.fast.get_mut(usize::from(n)) {
                    fast.pin = microvolts;
                }
            }
            None => {}
        }
    }
    fn trigger(&mut self, sink: u16, level: bool, ctx: &mut Ctx) {
        match names::sink(sink) {
            Some(Sink::Gate { group, input }) => {
                if let Some(index) = self.index(group) {
                    self.digital_input(index, true, input, level);
                }
            }
            Some(Sink::Trigger { group, input }) => {
                if let Some(index) = self.index(group) {
                    self.digital_input(index, false, input, level);
                }
            }
            Some(Sink::Fast { n, input }) => self.fast_input(n.into(), input, level, ctx),
            None => {}
        }
        self.settle(ctx);
    }
    fn freeze(&mut self, frozen: bool, ctx: &mut Ctx) {
        self.change_clock(ctx, |s| s.frozen = frozen);
        self.resume(ctx);
    }

    fn capabilities(&self) -> Vec<Capability> {
        capability::manifest(self)
    }
    fn save(&self) -> Vec<u8> {
        // Plain data in memory cannot fail to encode. An empty state is refused by `load`.
        postcard::to_stdvec(&self.state).unwrap_or_default()
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        let state: State = postcard::from_bytes(state).map_err(|e| StateError(e.to_string()))?;
        if state.groups.len() != self.state.groups.len()
            || state.fast.len() != self.state.fast.len()
        {
            return Err(StateError("EVADC of another device".into()));
        }
        self.state = state;
        self.stale = true;
        Ok(())
    }
}

impl Evadc {
    /// Starts waiting work after the clock or the debug state changed.
    fn resume(&mut self, ctx: &mut Ctx) {
        for n in 0..self.state.fast.len() {
            self.compare_if_running(n, ctx);
        }
        self.settle(ctx);
    }
}
