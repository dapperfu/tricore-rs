//! Capture/Compare Unit 6.
//!
//! Purpose: Model CCU60 and CCU61 for the iLLD timer, PWM, capture and block commutation drivers.
//! Rationale: Both timers and the delays give their next point of interest. One wake-up serves
//! the first of them, so a PWM costs events only at its edges and period matches.
//! Assumptions: The device appendices contain only the register overview and the connections.
//! The bit functions come from the iLLD headers. What these do not say is from knowledge of the
//! CCU6; the family manual is not available locally. The assumptions stand at the functions.
//! Constraints: Flags, shadow transfers and output changes of a match take effect together, at
//! the clock that ends the matching count.
//! Requirements: None
//! Plans: 78@plans/20270101_013114_tricore-emulator-parallel-build.md
//! Reference: TC37x appendix V2.0.0 chapter 27; iLLD TC3xx, Ccu6 drivers and SFR headers.
mod access;
mod counter;
mod inputs;

use crate::clock::{NEVER, Timebase, WAKE};
use crate::kernel::Kernel;
use crate::regs::{bit, field, load, save};
use counter::{Counter, Turn};
use inputs::{INPUTS, Input};
use serde::{Deserialize, Serialize};
use sim_kernel::Rate;
use sim_nets::{Drive, Logic};
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind,
    StateError, Token,
};
use tricore_memory::{Access, BusError, Width};

/// Which of the two units. Only CCU60 has the output trigger selection MOSEL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ccu6Unit {
    Ccu60,
    Ccu61,
}

/// Names of the output ports 0 to 6, in the order of the PSL and MODEN bits.
const OUTPUTS: [&str; 7] = [
    "CC60", "COUT60", "CC61", "COUT61", "CC62", "COUT62", "COUT63",
];
const COUT63: u32 = 6;

/// `Effect::Trigger` sources. SRn is a pulse, TRIGn of CCU60 is a level or a pulse.
pub const CCU6_SR: u16 = 0;
pub const CCU6_TRIG: u16 = 4;

/// Bits of IS, ISS, ISR and IEN.
mod flag {
    pub const T12OM: u32 = 6;
    pub const T12PM: u32 = 7;
    pub const T13CM: u32 = 8;
    pub const T13PM: u32 = 9;
    pub const TRPF: u32 = 10;
    /// Trap state. In ISS the bit is the software Hall compare.
    pub const TRPS: u32 = 11;
    pub const CHE: u32 = 12;
    pub const WHE: u32 = 13;
    pub const IDLE: u32 = 14;
    pub const STR: u32 = 15;
}

/// Position of the node pointer in INP for a flag.
const fn node(flag: u32) -> Option<u32> {
    match flag {
        0..=5 => Some(flag / 2 * 2),
        flag::T12OM | flag::T12PM => Some(10),
        flag::T13CM | flag::T13PM => Some(12),
        flag::TRPF | flag::WHE => Some(8),
        flag::CHE | flag::STR => Some(6),
        _ => None,
    }
}

const COMPARE: u32 = 1;
const HALL: u32 = 8;

/// Registers with a shadow register, grouped by the timer that transfers them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Shadowed {
    /// CC60 to CC62, and CC63.
    compare: [u32; 4],
    /// CMPSTAT bits 15:8: the passive state selections and T13IM.
    passive: u32,
    /// PSLR
    level: u32,
}

/// The CMPSTAT and PSLR bits that belong to T13.
const T13_PASSIVE: u32 = 0xC0;
const T13_LEVEL: u32 = 0x80;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct State {
    time: Timebase,
    rate: Option<Rate>,
    now: u64,
    kernel: Kernel,
    t12: Counter,
    t13: Counter,
    active: Shadowed,
    shadow: Shadowed,
    /// CC60ST to CC63ST.
    state: [bool; 4],
    dtc: u32,
    /// The ticks when the dead times end.
    dead: [u64; 3],
    msel: u32,
    tctr2: u32,
    modctr: u32,
    trpctr: u32,
    mcmouts: u32,
    mcmout: u32,
    mcmctr: u32,
    pisel: [u32; 2],
    mosel: u32,
    is: u32,
    ien: u32,
    inp: u32,
    /// CCPOS60 to CCPOS62: the sampled Hall pattern.
    hall: u32,
    hall_at: u64,
    /// Levels of all input ports.
    pins: u128,
    /// Levels of the selected inputs, by `Input`.
    selected: u32,
    outputs: u32,
    triggers: u32,
}

impl Default for State {
    fn default() -> Self {
        State {
            time: Timebase::default(),
            rate: None,
            now: 0,
            kernel: Kernel::default(),
            t12: Counter::default(),
            t13: Counter::default(),
            active: Shadowed::default(),
            shadow: Shadowed::default(),
            state: [false; 4],
            dtc: 0,
            dead: [NEVER; 3],
            msel: 0,
            tctr2: 0,
            modctr: 0,
            trpctr: 0,
            mcmouts: 0,
            mcmout: 0,
            mcmctr: 0,
            pisel: [0; 2],
            mosel: 0,
            is: 0,
            ien: 0,
            // From knowledge of the CCU6: SR0 for the channels, SR1 for Hall and errors, SR2
            // for T12 and SR3 for T13.
            inp: 0x3940,
            hall: 0,
            hall_at: NEVER,
            pins: 0,
            selected: 0,
            outputs: 0,
            triggers: 0,
        }
    }
}

/// Purpose: One capture/compare unit.
/// Requirements: None
/// Plans: 78@plans/20270101_013114_tricore-emulator-parallel-build.md
pub struct Ccu6 {
    unit: Ccu6Unit,
    state: State,
}

impl State {
    fn mode(&self, channel: usize) -> u32 {
        field(self.msel, 4 * channel as u32, 4)
    }
    /// Whether T12 makes compare events for a channel. In Hall mode channel 1 gives the phase
    /// delay and channel 2 the time-out.
    fn compares(&self, channel: usize) -> bool {
        match self.mode(channel) {
            COMPARE..=3 => true,
            HALL => channel > 0,
            _ => false,
        }
    }
    fn t12_steps(&self) -> u64 {
        let points = (0..3)
            .filter(|&n| self.compares(n))
            .map(|n| self.active.compare[n]);
        self.t12.steps(points)
    }
    fn t13_steps(&self) -> u64 {
        self.t13.steps(std::iter::once(self.active.compare[3]))
    }
    fn next(&self) -> u64 {
        let timers = [
            self.t12.tick_after(self.t12_steps()),
            self.t13.tick_after(self.t13_steps()),
            self.hall_at,
        ];
        timers.into_iter().chain(self.dead).min().unwrap_or(NEVER)
    }

    fn raise(&mut self, flag: u32, ctx: &mut Ctx) {
        self.is |= 1 << flag;
        if let Some(at) = node(flag).filter(|_| bit(self.ien, flag)) {
            self.request(field(self.inp, at, 2), ctx);
        }
    }
    /// A service request output. SR1 is also input T13HRH of the same unit.
    fn request(&mut self, line: u32, ctx: &mut Ctx) {
        ctx.service(IrqLine(line as u16));
        pulse(CCU6_SR + line as u16, ctx);
        for n in 0..3 {
            if self.trigger_line(n) == Some(line) {
                pulse(CCU6_TRIG + n as u16, ctx);
            }
        }
        if line == 1 && self.selection(Input::T13hr) == 7 {
            self.external_run(Input::T13hr, true, ctx);
            self.external_run(Input::T13hr, false, ctx);
        }
    }
    /// The service request output that TRIGn shows, if MOSEL selects one of this unit.
    fn trigger_line(&self, n: u32) -> Option<u32> {
        match field(self.mosel, 3 * n, 3) {
            4 => Some(1),
            6 => Some(3),
            _ => None,
        }
    }

    /// Moves T12 by `counts`, which end at the next point of interest or before.
    fn count_t12(&mut self, counts: u64, ctx: &mut Ctx) {
        if counts == 0 {
            return;
        }
        let due = counts >= self.t12_steps();
        let turn = self.t12.advance(counts);
        if !due {
            return;
        }
        match turn {
            Some(Turn::Wrap) => {
                self.t12_period_match(ctx);
                self.transfer_t12();
                if self.t12.single {
                    self.t12.running = false;
                }
            }
            Some(Turn::Peak) => {
                self.t12_period_match(ctx);
                self.transfer_t12();
            }
            Some(Turn::Bottom) => {
                self.raise(flag::T12OM, ctx);
                self.hall_source(5, ctx);
                self.channel_switch(3, ctx);
                self.transfer_t12();
                if self.t12.single {
                    self.t12.running = false;
                }
            }
            Some(Turn::Overflow) | None => {}
        }
        if turn.is_some_and(|t| t != Turn::Peak) {
            self.t12_zero(ctx);
        } else {
            self.compare_t12(ctx);
        }
    }
    fn t12_period_match(&mut self, ctx: &mut Ctx) {
        self.raise(flag::T12PM, ctx);
        self.sync_t13(5, false, ctx);
        self.hall_source(4, ctx);
        self.channel_switch(5, ctx);
    }
    fn t12_zero(&mut self, ctx: &mut Ctx) {
        for n in 0..3 {
            if self.compares(n) && self.active.compare[n] != 0 {
                self.set_state(n, false);
            }
        }
        self.compare_t12(ctx);
        self.sync_t13(6, false, ctx);
        self.zero_match(2, ctx);
    }
    /// Compare matches at the current count.
    fn compare_t12(&mut self, ctx: &mut Ctx) {
        let down = self.t12.down;
        for n in 0..3 {
            if !self.compares(n) || self.active.compare[n] != self.t12.value {
                continue;
            }
            self.set_state(n, !down);
            self.raise(2 * n as u32 + u32::from(down), ctx);
            self.sync_t13(n as u32 + 1, down, ctx);
            self.sync_t13(4, down, ctx);
            if n == 1 {
                self.hall_source(6 + u32::from(down), ctx);
                self.channel_switch(4, ctx);
            }
        }
    }
    fn count_t13(&mut self, counts: u64, ctx: &mut Ctx) {
        if counts == 0 {
            return;
        }
        let due = counts >= self.t13_steps();
        let turn = self.t13.advance(counts);
        if !due {
            return;
        }
        if turn == Some(Turn::Wrap) {
            self.raise(flag::T13PM, ctx);
            self.hall_source(2, ctx);
            self.channel_switch(2, ctx);
            self.transfer_t13();
            if self.t13.single {
                self.t13.running = false;
            }
        }
        if turn.is_some() {
            self.state[3] = false;
        }
        self.compare_t13(ctx);
        if turn.is_some() {
            self.zero_match(1, ctx);
        }
    }
    fn compare_t13(&mut self, ctx: &mut Ctx) {
        if self.active.compare[3] == self.t13.value {
            self.state[3] = true;
            self.raise(flag::T13CM, ctx);
            self.hall_source(1, ctx);
        }
    }

    fn start_t12(&mut self, ctx: &mut Ctx) {
        if !self.t12.running {
            self.t12.start(self.now);
            // A compare value equal to the start value is a match in the first count.
            if !self.t12.down {
                self.compare_t12(ctx);
            }
        }
    }
    fn start_t13(&mut self, ctx: &mut Ctx) {
        if !self.t13.running {
            self.t13.start(self.now);
            self.compare_t13(ctx);
        }
    }
    /// T13TEC and T13TED: a T12 event starts T13.
    fn sync_t13(&mut self, event: u32, down: bool, ctx: &mut Ctx) {
        let direction = if down { 2 } else { 1 };
        if field(self.tctr2, 2, 3) == event && field(self.tctr2, 5, 2) & direction != 0 {
            self.start_t13(ctx);
        }
    }

    /// T12 shadow transfer, if it is enabled.
    fn transfer_t12(&mut self) {
        if std::mem::take(&mut self.t12.transfer) {
            self.t12.period = self.t12.period_shadow;
            for n in 0..3 {
                // In the capture modes these are capture registers.
                if self.compares(n) || self.mode(n) == 0 {
                    self.active.compare[n] = self.shadow.compare[n];
                }
            }
            let (a, s) = (&mut self.active, &self.shadow);
            a.passive = a.passive & T13_PASSIVE | s.passive & !T13_PASSIVE;
            a.level = a.level & T13_LEVEL | s.level & !T13_LEVEL;
        }
    }
    fn transfer_t13(&mut self) {
        if std::mem::take(&mut self.t13.transfer) {
            self.t13.period = self.t13.period_shadow;
            let (a, s) = (&mut self.active, &self.shadow);
            a.compare[3] = s.compare[3];
            a.passive = a.passive & !T13_PASSIVE | s.passive & T13_PASSIVE;
            a.level = a.level & !T13_LEVEL | s.level & T13_LEVEL;
        }
    }

    /// Changes a state bit of T12. Each change starts the dead time of its channel.
    fn set_state(&mut self, n: usize, on: bool) {
        if self.state[n] != on {
            self.state[n] = on;
            let counts = u64::from(field(self.dtc, 0, 8));
            if bit(self.dtc, 8 + n as u32) && counts != 0 && self.mode(n) != HALL {
                self.dead[n] = self.now.saturating_add(counts * self.t12.divider());
            }
        }
    }

    /// SWSEL: an event asks for the next multi-channel pattern.
    fn channel_switch(&mut self, event: u32, ctx: &mut Ctx) {
        if field(self.mcmctr, 0, 3) == event {
            self.mcmout |= REMINDER;
            if field(self.mcmctr, 4, 2) == 0 {
                self.transfer_pattern(ctx);
            }
        }
    }
    /// A zero match of T13 (1) or T12 (2), as SWSYN and TRPM select them.
    fn zero_match(&mut self, timer: u32, ctx: &mut Ctx) {
        if self.mcmout & REMINDER != 0 && field(self.mcmctr, 4, 2) == timer {
            self.transfer_pattern(ctx);
        }
        let trap_sync = match field(self.trpctr, 0, 2) {
            0 => 2,
            1 => 1,
            _ => 0,
        };
        if trap_sync == timer && !bit(self.is, flag::TRPF) {
            self.is &= !(1 << flag::TRPS);
        }
    }
    fn transfer_pattern(&mut self, ctx: &mut Ctx) {
        self.mcmout = self.mcmouts & (PATTERN | HALL_PATTERNS);
        self.raise(flag::STR, ctx);
    }

    /// HSYNC: an event that samples the Hall inputs, after the delay of dead time counter 0.
    fn hall_source(&mut self, event: u32, ctx: &mut Ctx) {
        if self.mode(0) != HALL || field(self.msel, 12, 3) != event {
            return;
        }
        let delay = match field(self.dtc, 0, 8) {
            n if !bit(self.msel, 15) => u64::from(n) * self.t12.divider(),
            _ => 0,
        };
        if delay == 0 {
            self.sample_hall(ctx);
        } else {
            self.hall_at = self.now.saturating_add(delay);
        }
    }
    fn sample_hall(&mut self, ctx: &mut Ctx) {
        self.hall = field(self.selected, Input::Ccpos0 as u32, 3);
        let expected = field(self.mcmout, 8, 3);
        let current = field(self.mcmout, 11, 3);
        if self.hall == expected {
            // Channel 0 measures the time between correct Hall events.
            self.active.compare[0] = self.t12.value & 0xFFFF;
            self.t12.value = 0;
            self.t12.down = false;
            self.raise(flag::CHE, ctx);
            self.channel_switch(1, ctx);
        } else if self.hall != current {
            self.raise(flag::WHE, ctx);
            if bit(self.ien, flag::IDLE) {
                self.is |= 1 << flag::IDLE;
                self.mcmout &= !PATTERN;
            }
            // WHE_N can be the trap input.
            self.refresh_inputs(ctx);
        }
    }

    /// Applies the trap input. TRPF follows it, or stays set with TRPM2 = 1.
    fn update_trap(&mut self, ctx: &mut Ctx) {
        let active = bit(self.trpctr, 15) && !self.input_level(Input::Ctrap);
        if active {
            if !bit(self.is, flag::TRPF) {
                self.raise(flag::TRPF, ctx);
            }
        } else if !bit(self.trpctr, 2) {
            self.is &= !(1 << flag::TRPF);
        }
        if bit(self.is, flag::TRPF) {
            self.is |= 1 << flag::TRPS;
        } else if field(self.trpctr, 0, 2) == 3 {
            self.is &= !(1 << flag::TRPS);
        }
    }

    /// The seven output levels.
    fn output_levels(&self) -> u32 {
        let trap = if bit(self.is, flag::TRPS) {
            self.trpctr >> 8
        } else {
            0
        };
        let t13 = self.state[3] != bit(self.active.passive, 7);
        let mut active = 0;
        for k in 0..COUT63 {
            let n = k as usize / 2;
            let (by_t12, by_t13) = (bit(self.modctr, k), bit(self.modctr, 8 + k));
            let by_pattern = bit(self.modctr, 7);
            let t12 = self.state[n] != bit(self.active.passive, k) && self.dead[n] == NEVER;
            let on = (by_t12 || by_t13 || by_pattern)
                && (!by_t12 || t12)
                && (!by_t13 || t13)
                && (!by_pattern || bit(self.mcmout, k));
            active |= u32::from(on) << k;
        }
        let t13_output = self.state[3] != bit(self.active.passive, COUT63);
        active |= u32::from(bit(self.modctr, 15) && t13_output) << COUT63;
        // TRPEN has bits 5:0 for T12 and bit 6 for COUT63. PSL63 is bit 7.
        active &= !trap;
        let passive = field(self.active.level, 0, 6) | field(self.active.level, 7, 1) << COUT63;
        (active ^ passive) & 0x7F
    }
    fn show_outputs(&mut self, unit: Ccu6Unit, all: bool, ctx: &mut Ctx) {
        let levels = self.output_levels();
        let changed = if all { 0x7F } else { levels ^ self.outputs };
        self.outputs = levels;
        for k in 0..OUTPUTS.len() {
            if bit(changed, k as u32) {
                ctx.output(Port(k as u16), Drive::strong(bit(levels, k as u32)));
            }
        }
        if unit == Ccu6Unit::Ccu60 {
            self.show_triggers(all, ctx);
        }
    }
    fn show_triggers(&mut self, all: bool, ctx: &mut Ctx) {
        for n in 0..3 {
            let value = field(self.mosel, 3 * n, 3);
            let level = match value {
                0 => bit(self.outputs, COUT63),
                2 => bit(self.outputs, 2 * n),
                1 => self.peer(0),
                3 => self.peer(n + 1),
                _ => false,
            };
            if all || level != bit(self.triggers, n) {
                self.triggers = self.triggers & !(1 << n) | u32::from(level) << n;
                let source = CCU6_TRIG + n as u16;
                ctx.push(Effect::Trigger { source, level });
            }
        }
    }

    fn advance(&mut self, tick: u64, ctx: &mut Ctx) {
        loop {
            let next = self.next();
            let at = next.min(tick);
            self.now = self.now.max(at);
            let (t12, t13) = (self.t12.due(self.now), self.t13.due(self.now));
            self.count_t12(t12, ctx);
            self.count_t13(t13, ctx);
            for end in &mut self.dead {
                if *end <= self.now {
                    *end = NEVER;
                }
            }
            if self.hall_at <= self.now {
                self.hall_at = NEVER;
                self.sample_hall(ctx);
            }
            if next > tick {
                break;
            }
        }
    }
}

/// MCMOUT: pattern, reminder flag and Hall patterns.
const PATTERN: u32 = 0x3F;
const REMINDER: u32 = 1 << 6;
const HALL_PATTERNS: u32 = 0x3F00;

fn pulse(source: u16, ctx: &mut Ctx) {
    for level in [true, false] {
        ctx.push(Effect::Trigger { source, level });
    }
}

impl Ccu6 {
    pub fn new(unit: Ccu6Unit) -> Self {
        Ccu6 {
            unit,
            state: State::default(),
        }
    }
    fn catch_up(&mut self, ctx: &mut Ctx) {
        let tick = self.state.time.tick(ctx.now());
        self.run_to(tick, ctx);
    }
    /// Shows the output changes after each step, so that none of them is lost.
    fn run_to(&mut self, tick: u64, ctx: &mut Ctx) {
        while self.state.next() <= tick {
            let next = self.state.next();
            self.state.advance(next, ctx);
            self.state.show_outputs(self.unit, false, ctx);
        }
        self.state.advance(tick, ctx);
    }
    fn finish(&mut self, ctx: &mut Ctx) {
        self.state.show_outputs(self.unit, false, ctx);
        let next = self.state.next();
        self.state.time.arm(next, ctx);
    }
    fn gate(&mut self, ctx: &mut Ctx) {
        let s = &mut self.state;
        let rate = s.rate.filter(|_| s.kernel.clocked());
        s.time.set_rate(ctx.now(), rate);
        s.refresh_inputs(ctx);
    }
    fn clear(&mut self, full: bool, ctx: &mut Ctx) {
        let old = std::mem::take(&mut self.state);
        self.state.time = old.time;
        self.state.rate = old.rate;
        self.state.now = old.now;
        self.state.pins = old.pins;
        if !full {
            self.state.kernel = old.kernel;
        }
        self.gate(ctx);
        self.state.show_outputs(self.unit, true, ctx);
    }
}

impl Peripheral for Ccu6 {
    /// Outputs `CC60`, `COUT60` and so on; inputs such as `CC60INA`, `CTRAPA`, `CCPOS0A`,
    /// `T12HRA`. CCU60 also takes `PEER_COUT63`, `PEER_CC60` to `PEER_CC62`, `PEER_SR1` and
    /// `PEER_SR3` from CCU61 for its TRIG outputs.
    fn port(&self, name: &str) -> Option<Port> {
        let output = OUTPUTS.iter().position(|n| *n == name);
        output
            .map(|n| Port(n as u16))
            .or_else(|| inputs::port(name))
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        let n: u16 = name.strip_prefix("SR")?.parse().ok()?;
        (n < 4).then_some(IrqLine(n))
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Spb]
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        self.state.now = self.state.now.max(self.state.time.tick(ctx.now()));
        self.clear(kind != ResetKind::Module, ctx);
        self.finish(ctx);
    }
    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        self.catch_up(ctx);
        self.finish(ctx);
        self.load_register(offset, width)
            .map_err(|f| f.at(offset, width, Access::Read))
    }
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        self.catch_up(ctx);
        let result = self.store_register(offset, width, data, ctx);
        self.finish(ctx);
        result.map_err(|f| f.at(offset, width, Access::Write))
    }
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        self.load_register(offset, width).ok()
    }
    fn steady(&self, offset: u32, _width: Width) -> bool {
        !access::counts(offset)
    }
    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        if token == WAKE {
            self.state.time.wake_consumed();
            self.catch_up(ctx);
            self.finish(ctx);
        }
    }
    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        if clock == Clock::Spb {
            self.catch_up(ctx);
            self.state.rate = rate;
            self.gate(ctx);
            self.finish(ctx);
        }
    }
    fn input(&mut self, port: Port, level: Logic, ctx: &mut Ctx) {
        let index = port.0.checked_sub(inputs::FIRST_INPUT);
        let Some(index) = index.filter(|n| *n < INPUTS) else {
            return;
        };
        let level = match level {
            Logic::High => true,
            Logic::Low => false,
            // A floating or conflicting pad keeps the level that the input had.
            Logic::HighZ | Logic::Unknown => return,
        };
        self.catch_up(ctx);
        self.state.set_pin(index, level, ctx);
        self.finish(ctx);
    }
    fn capabilities(&self) -> Vec<Capability> {
        CAPABILITIES
            .iter()
            .map(|(feature, status, note)| Capability {
                feature: format!("CCU6 {feature}"),
                status: *status,
                note: (*note).into(),
            })
            .collect()
    }
    fn save(&self) -> Vec<u8> {
        save(&self.state)
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        self.state = load(state)?;
        Ok(())
    }
}

const CAPABILITIES: &[(&str, CapabilityStatus, &str)] = &[
    (
        "T12 and T13",
        CapabilityStatus::Partial,
        "Edge and center aligned, single shot, external run and count, shadow transfer, dead time. Family manual not available locally: details are from knowledge of the CCU6.",
    ),
    (
        "capture",
        CapabilityStatus::Partial,
        "Double register capture modes 4 to 7. The multi-input modes 10 to 14 and the hysteresis mode 9 are reported as unsupported.",
    ),
    (
        "trap, multi-channel and Hall mode",
        CapabilityStatus::Partial,
        "Not the shadow transfer enable by a pattern change (STE12U, STE12D, STE13U).",
    ),
    (
        "input monitoring and lost indicator",
        CapabilityStatus::Unsupported,
        "IMON and LI are reported as unsupported.",
    ),
    (
        "suspend, access enable",
        CapabilityStatus::Partial,
        "Registers are stored without effect.",
    ),
];
