//! General Purpose Timer Unit GPT12: timers T2 to T6 and the capture/reload register.
//!
//! Purpose: Model GPT120 for the iLLD timer, capture, PWM and incremental encoder usage.
//! Rationale: A timer that counts a prescaler clock needs an event only at its overflow. All
//! other counts come from input edges or from the overflow of a core timer.
//! Assumptions: The device appendix contains only the connections. The bit functions come from
//! the iLLD headers and drivers. What these do not say is from knowledge of the GPT12 of the
//! C166 and XE166 families; the TC3xx family manual is not available locally.
//! Constraints: The prescalers run freely, so the first count comes up to one prescaler period
//! after the start.
//! Requirements: None
//! Plans: 78@plans/20270101_013114_tricore-emulator-parallel-build.md
//! Reference: TC37x appendix V2.0.0 chapter 28; iLLD TC3xx, Gpt12 drivers and SFR headers.
mod access;
mod inputs;

use crate::clock::{Divider, NEVER, Timebase, WAKE};
use crate::kernel::Kernel;
use crate::regs::{bit, field, load, save};
use inputs::{Input, Signal};
use serde::{Deserialize, Serialize};
use sim_kernel::Rate;
use sim_nets::{Drive, Logic};
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind,
    StateError, Token,
};
use tricore_memory::{Access, BusError, Width};

/// `Effect::Trigger` source: a pulse at each overflow and underflow of T6.
pub const GPT12_T6OFL: u16 = 0;

const T3OUT: Port = Port(0);
const T6OUT: Port = Port(1);
const LINES: [&str; 6] = ["T2", "T3", "T4", "T5", "T6", "CIRQ"];
const CIRQ: u16 = 5;

/// Timer indices.
const T2: usize = 0;
const T3: usize = 1;
const T4: usize = 2;
const T5: usize = 3;
const T6: usize = 4;

/// TxM
mod mode {
    pub const TIMER: u32 = 0;
    pub const COUNTER: u32 = 1;
    pub const GATED_LOW: u32 = 2;
    pub const GATED_HIGH: u32 = 3;
    pub const RELOAD: u32 = 4;
    pub const CAPTURE: u32 = 5;
    pub const ROTATION: u32 = 6;
    pub const EDGE: u32 = 7;
}

/// Bits of the TxCON registers.
mod con {
    pub const RUN: u32 = 6;
    pub const UD: u32 = 7;
    pub const UDE: u32 = 8;
    /// Remote control in T2, T4 and T5; output enable in T3 and T6.
    pub const RC_OE: u32 = 9;
    /// Toggle latch of T3 and T6.
    pub const OTL: u32 = 10;
    pub const CT3: u32 = 10;
    pub const CLRT2EN: u32 = 10;
    pub const CLRT3EN: u32 = 11;
    pub const IRDIS: u32 = 12;
    pub const EDGE: u32 = 13;
    pub const CHDIR: u32 = 14;
    pub const RDIR: u32 = 15;
    /// T5CLR and T6CLR.
    pub const CLEAR: u32 = 14;
    /// T5SC and T6SR.
    pub const CAPREL: u32 = 15;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Timer {
    con: u32,
    value: u32,
    /// Clock edges that `value` contains.
    seen: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct State {
    time: Timebase,
    rate: Option<Rate>,
    now: u64,
    kernel: Kernel,
    pisel: u32,
    timers: [Timer; 5],
    caprel: u32,
    /// Levels of all input ports.
    pins: u64,
    /// Levels of the selected inputs, by `Input::index`.
    selected: u32,
    outputs: [bool; 2],
}

/// Purpose: The GPT120 module.
/// Requirements: None
/// Plans: 78@plans/20270101_013114_tricore-emulator-parallel-build.md
#[derive(Default)]
pub struct Gpt12 {
    state: State,
}

/// The core timer whose toggle latch and run bit a timer can use.
fn core_of(n: usize) -> usize {
    if n >= T5 { T6 } else { T3 }
}

impl State {
    fn mode(&self, n: usize) -> u32 {
        field(self.timers[n].con, 3, 3)
    }
    fn choice(&self, n: usize) -> u32 {
        field(self.timers[n].con, 0, 3)
    }
    fn running(&self, n: usize) -> bool {
        let core = core_of(n);
        let remote = n != core && bit(self.timers[n].con, con::RC_OE);
        bit(self.timers[if remote { core } else { n }].con, con::RUN)
    }
    fn level(&self, n: usize, signal: Signal) -> bool {
        bit(self.selected, Input::Timer(n, signal).index())
    }
    /// The prescaler clock of a timer: fGPT / (BPSx * 2^TxI).
    fn clock(&self, n: usize) -> Option<Divider> {
        let gate = self.level(n, Signal::In);
        let counts = match self.mode(n) {
            mode::TIMER => true,
            mode::GATED_LOW => !gate,
            mode::GATED_HIGH => gate,
            _ => false,
        };
        if !counts || !self.running(n) {
            return None;
        }
        let select = field(self.timers[core_of(n)].con, 11, 2) as usize;
        let block: u64 = if n < T5 {
            [8, 4, 32, 16][select]
        } else {
            [4, 2, 16, 8][select]
        };
        Some(Divider::every(0, block << self.choice(n)))
    }
    fn down(&self, n: usize) -> bool {
        let con = self.timers[n].con;
        let external = bit(con, con::UDE) && self.level(n, Signal::Eud);
        bit(con, con::UD) != external
    }

    fn steps(&self, n: usize) -> u64 {
        let value = u64::from(self.timers[n].value);
        if self.down(n) {
            value + 1
        } else {
            0x1_0000 - value
        }
    }
    fn next(&self) -> u64 {
        (0..self.timers.len())
            .filter_map(|n| {
                let clock = self.clock(n)?;
                Some(clock.tick_of(self.timers[n].seen + self.steps(n)))
            })
            .min()
            .unwrap_or(NEVER)
    }
    /// Takes the clock edges again after a change of a mode, an input or a run bit.
    fn restart(&mut self) {
        for n in 0..self.timers.len() {
            let edges = self.clock(n).map_or(0, |c| c.edges(self.now));
            self.timers[n].seen = edges;
        }
    }
    fn advance(&mut self, tick: u64, ctx: &mut Ctx) {
        loop {
            let next = self.next();
            self.now = self.now.max(next.min(tick));
            let mut due = [0; 5];
            for (n, due) in due.iter_mut().enumerate() {
                if let Some(clock) = self.clock(n) {
                    let edges = clock.edges(self.now);
                    *due = edges.saturating_sub(self.timers[n].seen);
                    self.timers[n].seen = edges;
                }
            }
            // The auxiliary timers count before a core timer can reload from them.
            for n in [T2, T4, T3, T5, T6] {
                self.count(n, due[n], self.down(n), ctx);
            }
            if next > tick {
                break;
            }
        }
    }

    /// Counts a timer by not more than the steps to its next overflow or underflow.
    fn count(&mut self, n: usize, counts: u64, down: bool, ctx: &mut Ctx) {
        let counts = counts.min(0x1_0000) as u32;
        let value = self.timers[n].value;
        let (value, over) = if down {
            (value.wrapping_sub(counts), value < counts)
        } else {
            (value + counts, value + counts > 0xFFFF)
        };
        self.timers[n].value = value & 0xFFFF;
        if over {
            self.overflow(n, ctx);
        }
    }
    fn overflow(&mut self, n: usize, ctx: &mut Ctx) {
        // In the incremental modes T2 to T4 report rotation or edges instead.
        if self.mode(n) < mode::ROTATION {
            self.request(n, ctx);
        }
        if n != core_of(n) {
            return;
        }
        self.timers[n].con ^= 1 << con::OTL;
        let edge = if bit(self.timers[n].con, con::OTL) {
            1
        } else {
            2
        };
        self.show_outputs(false, ctx);
        if n == T6 {
            for level in [true, false] {
                ctx.push(Effect::Trigger {
                    source: GPT12_T6OFL,
                    level,
                });
            }
            if bit(self.timers[T6].con, con::CAPREL) {
                self.timers[T6].value = self.caprel;
            }
            self.latch_edge(T5, edge, ctx);
        } else {
            self.latch_edge(T2, edge, ctx);
            self.latch_edge(T4, edge, ctx);
        }
    }
    /// An edge of T3OTL or T6OTL at a timer that can use it. Bit 2 of TxI selects the latch.
    fn latch_edge(&mut self, n: usize, edge: u32, ctx: &mut Ctx) {
        let choice = self.choice(n);
        if bit(choice, 2) && choice & edge != 0 {
            match self.mode(n) {
                mode::COUNTER if self.running(n) => self.count(n, 1, self.down(n), ctx),
                mode::RELOAD => self.reload(n, ctx),
                _ => {}
            }
        }
    }
    fn reload(&mut self, n: usize, ctx: &mut Ctx) {
        self.timers[T3].value = self.timers[n].value;
        self.request(n, ctx);
    }
    fn request(&self, n: usize, ctx: &mut Ctx) {
        // The iLLD encoder driver uses TxIRDIS to switch off any request of T2 and T4.
        if !matches!(n, T2 | T4) || !bit(self.timers[n].con, con::IRDIS) {
            ctx.service(IrqLine(n as u16));
        }
    }

    /// An edge of TxIN.
    fn in_edge(&mut self, n: usize, rising: bool, ctx: &mut Ctx) {
        let edge = if rising { 1 } else { 2 };
        let choice = self.choice(n);
        let hit = !bit(choice, 2) && choice & edge != 0;
        match self.mode(n) {
            mode::COUNTER if hit && self.running(n) => self.count(n, 1, self.down(n), ctx),
            mode::RELOAD if hit => self.reload(n, ctx),
            mode::CAPTURE if hit => {
                self.timers[n].value = self.timers[T3].value;
                self.request(n, ctx);
            }
            mode::ROTATION | mode::EDGE if matches!(choice, 1 | 3) => {
                self.rotate(n, rising == self.level(n, Signal::Eud), ctx);
            }
            _ => {}
        }
        if n == T4 && !rising && bit(self.timers[T4].con, con::CLRT3EN) {
            self.timers[T3].value = 0;
        }
        if n == T3 {
            self.t3_capture(1, ctx);
        }
    }
    /// An edge of TxEUD. The timer and counter modes take its level when they count.
    fn eud_edge(&mut self, n: usize, rising: bool, ctx: &mut Ctx) {
        if matches!(self.mode(n), mode::ROTATION | mode::EDGE) && matches!(self.choice(n), 2 | 3) {
            self.rotate(n, rising != self.level(n, Signal::In), ctx);
        }
        if n == T4 && !rising && bit(self.timers[T4].con, con::CLRT2EN) {
            self.timers[T2].value = 0;
        }
        if n == T3 {
            self.t3_capture(2, ctx);
        }
    }
    /// A count in the incremental interface modes. `down` is the direction that the two phases
    /// give: TxIN before TxEUD counts up.
    fn rotate(&mut self, n: usize, down: bool, ctx: &mut Ctx) {
        if !self.running(n) {
            return;
        }
        let old = self.timers[n].con;
        let down = bit(old, con::UD) != (bit(old, con::UDE) && down);
        let changed = bit(old, con::RDIR) != down;
        let t = &mut self.timers[n];
        t.con = old & !(1 << con::RDIR) | u32::from(down) << con::RDIR | 1 << con::EDGE;
        if changed {
            t.con |= 1 << con::CHDIR;
        }
        if self.mode(n) == mode::EDGE || changed {
            self.request(n, ctx);
        }
        self.count(n, 1, down, ctx);
    }

    /// CT3: an edge of T3IN (1) or T3EUD (2) as capture trigger.
    fn t3_capture(&mut self, signal: u32, ctx: &mut Ctx) {
        let con = self.timers[T5].con;
        if bit(con, con::CT3) && field(con, 12, 2) & signal != 0 {
            self.capture(ctx);
        }
    }
    fn capin_edge(&mut self, rising: bool, ctx: &mut Ctx) {
        let con = self.timers[T5].con;
        let edge = if rising { 1 } else { 2 };
        if !bit(con, con::CT3) && field(con, 12, 2) & edge != 0 {
            self.capture(ctx);
        }
    }
    /// The trigger of CAPREL. Without T5SC it only makes the service request.
    fn capture(&mut self, ctx: &mut Ctx) {
        if bit(self.timers[T5].con, con::CAPREL) {
            self.caprel = self.timers[T5].value;
        }
        for n in [T5, T6] {
            if bit(self.timers[n].con, con::CLEAR) {
                self.timers[n].value = 0;
            }
        }
        ctx.service(IrqLine(CIRQ));
    }

    /// T3OUT and T6OUT show the toggle latches. A disabled output is low.
    fn show_outputs(&mut self, all: bool, ctx: &mut Ctx) {
        for (k, (n, port)) in [(T3, T3OUT), (T6, T6OUT)].into_iter().enumerate() {
            let con = self.timers[n].con;
            let level = bit(con, con::RC_OE) && bit(con, con::OTL);
            if all || level != self.outputs[k] {
                self.outputs[k] = level;
                ctx.output(port, Drive::strong(level));
            }
        }
    }
}

impl Gpt12 {
    pub fn new() -> Self {
        Self::default()
    }
    fn catch_up(&mut self, ctx: &mut Ctx) {
        let tick = self.state.time.tick(ctx.now());
        self.state.advance(tick, ctx);
    }
    fn arm(&mut self, ctx: &mut Ctx) {
        let next = self.state.next();
        self.state.time.arm(next, ctx);
    }
    fn gate(&mut self, ctx: &mut Ctx) {
        let s = &mut self.state;
        s.time.set_source(ctx.now(), s.rate);
        s.time.set_running(ctx.now(), s.kernel.clocked());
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
        self.state.show_outputs(true, ctx);
    }
}

impl Peripheral for Gpt12 {
    /// Outputs `T3OUT` and `T6OUT`; inputs such as `T2INA`, `T2EUDB`, `T3INC`, `CAPINA`.
    fn port(&self, name: &str) -> Option<Port> {
        match name {
            "T3OUT" => Some(T3OUT),
            "T6OUT" => Some(T6OUT),
            _ => inputs::port(name),
        }
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        let n = LINES.iter().position(|l| *l == name)?;
        Some(IrqLine(n as u16))
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Spb]
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        self.state.now = self.state.now.max(self.state.time.tick(ctx.now()));
        self.clear(kind != ResetKind::Module, ctx);
        self.arm(ctx);
    }
    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        self.catch_up(ctx);
        self.arm(ctx);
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
        self.arm(ctx);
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
            self.arm(ctx);
        }
    }
    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        if clock == Clock::Spb {
            self.catch_up(ctx);
            self.state.rate = rate;
            self.gate(ctx);
            self.arm(ctx);
        }
    }
    fn input(&mut self, port: Port, level: Logic, ctx: &mut Ctx) {
        let index = port.0.checked_sub(inputs::FIRST_INPUT);
        let (Some(index), Some(level)) = (index.filter(|n| *n < inputs::INPUTS), level.known())
        else {
            return;
        };
        self.catch_up(ctx);
        let pins = self.state.pins;
        self.state.pins = pins & !(1 << index) | u64::from(level) << index;
        self.state.refresh_inputs(ctx);
        self.arm(ctx);
    }
    /// The sink numbers are the numbers of the input ports.
    fn trigger(&mut self, sink: u16, level: bool, ctx: &mut Ctx) {
        self.input(Port(sink), Logic::from_bool(level), ctx);
    }
    fn capabilities(&self) -> Vec<Capability> {
        CAPABILITIES
            .iter()
            .map(|(feature, status, note)| Capability {
                feature: format!("GPT12 {feature}"),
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
        "T2 to T6 and CAPREL",
        CapabilityStatus::Modeled,
        "Timer, counter, gated, reload, capture and incremental interface modes, concatenation. Family manual not available locally: details are from knowledge of the C166 and XE166 GPT12.",
    ),
    (
        "CAPIN inputs C and D",
        CapabilityStatus::Unsupported,
        "Selecting one is reported as unsupported.",
    ),
    (
        "suspend, access enable",
        CapabilityStatus::Partial,
        "Registers are stored without effect.",
    ),
];
