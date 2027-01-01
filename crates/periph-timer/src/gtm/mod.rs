//! Generic Timer Module.
//!
//! Purpose: Model the GTM parts that the iLLD timer, PWM and capture drivers use.
//! Rationale: One loop handles the matches of all channels in tick order, so trigger chains and
//! synchronous updates need no events of their own.
//! Assumptions: Behavior that the device appendices and iLLD do not describe is from knowledge
//! of the GTM specification. Each such place says so.
//! Requirements: None
//! Plans: 78@plans/20270101_013114_tricore-emulator-parallel-build.md
//! Reference: TC37x appendix V2.0.0 chapter 26; iLLD TC3xx, Gtm drivers and SFR headers.
mod access;
mod capture;
mod cmu;
mod config;
mod dtm;
mod group;
mod irq;
mod output;
mod tbu;
mod tim;

pub use config::{FIRST_INPUT, GtmDevice};

use crate::clock::{Divider, NEVER, Timebase, WAKE};
use crate::kernel::Kernel;
use crate::regs::{bit, field, load, save};
use capture::TimModule;
use cmu::{Cmu, CmuClock};
use config::{ATOM_CHANNELS, Config, Connections, Source, TOM_CHANNELS, tout_port};
use dtm::{Dtm, DtmClock};
use group::Group;
use irq::Irq;
use output::{Outcome, Output};
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use sim_nets::{Drive, Logic};
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind,
    StateError, Token,
};
use tbu::Tbu;
use tricore_memory::{Access, BusError, Width};

/// Interrupt lines: `TOMiSRp` is `i * 8 + p`, the other kinds follow from these numbers.
const FIRST_ATOM_LINE: u16 = 0x100;
const FIRST_TIM_LINE: u16 = 0x200;

/// `Effect::Trigger` sources: ADC_TRIGi bit b is `i * 12 + b`.
const ADC_TRIGGERS_PER_UNIT: usize = 12;

/// The registers and counters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct State {
    time: Timebase,
    rate: Option<Rate>,
    /// The module tick up to which all matches are done.
    now: u64,
    kernel: Kernel,
    /// GTM_CTRL
    ctrl: u32,
    bridge: u32,
    irq: [u32; 2],
    clusters: u32,
    cmu: Cmu,
    tbu: Tbu,
    outputs: Vec<OutputSlot>,
    groups: Vec<Group>,
    dtms: Vec<Dtm>,
    tout: Vec<u32>,
    adc: Vec<u32>,
    /// Levels behind the dead time units: OUT and OUT_N of each channel.
    levels: Vec<[bool; 2]>,
    tims: Vec<TimModule>,
    /// Levels of `Connections::inputs`.
    inputs: Vec<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct OutputSlot {
    channel: Output,
    irq: Irq,
    /// Edges of the channel clock that the counter contains.
    seen: u64,
    /// The tick of the next match.
    next: u64,
}

/// Purpose: The GTM of one device.
/// Requirements: None
/// Plans: 78@plans/20270101_013114_tricore-emulator-parallel-build.md
pub struct Gtm {
    config: &'static Config,
    connections: Connections,
    state: State,
    /// Consumers of each output level: TOUT numbers, and ADC triggers after them. Derived from
    /// the select registers.
    users: Vec<Vec<u16>>,
    /// The TIMs that select each input, as bit masks. Derived from the input selection.
    followers: Vec<u32>,
    /// The result of `next`, while it is known.
    due: Option<u64>,
}

impl State {
    fn new(config: &Config, connections: &Connections) -> Self {
        let channels = config.output_channels();
        let slot = |n: usize| OutputSlot {
            channel: Output::new(n >= config.tom_channels()),
            irq: Irq::default(),
            seen: 0,
            next: NEVER,
        };
        let mut clusters = 0;
        for n in 0..config.clusters.len() {
            clusters |= 2 << (2 * n);
        }
        State {
            time: Timebase::default(),
            rate: None,
            now: 0,
            kernel: Kernel::default(),
            ctrl: 1,
            bridge: 0,
            irq: [0; 2],
            clusters,
            cmu: Cmu::default(),
            tbu: Tbu::default(),
            outputs: (0..channels).map(slot).collect(),
            groups: vec![Group::default(); channels / 8],
            dtms: vec![Dtm::default(); 2 * (config.tom_dtms + config.atom_dtms)],
            tout: vec![0; connections.tout.len().div_ceil(8)],
            adc: vec![0; connections.adc.len().div_ceil(ADC_TRIGGERS_PER_UNIT) * 2],
            levels: vec![[true, false]; channels],
            tims: vec![TimModule::default(); config.tims],
            inputs: vec![false; connections.inputs.len()],
        }
    }
    /// Clock divider of a cluster. Zero is a stopped cluster.
    fn cluster(&self, n: usize) -> u64 {
        u64::from(field(self.clusters, 2 * (n as u32 & 15), 2))
    }
    fn cmu_clock(&self, clock: CmuClock) -> Option<Divider> {
        self.cmu.clock(clock, self.cluster(0))
    }
}

impl Gtm {
    pub fn new(device: GtmDevice) -> Self {
        let config = device.config();
        let connections = Connections::of(config);
        let mut gtm = Gtm {
            state: State::new(config, &connections),
            config,
            connections,
            users: Vec::new(),
            followers: Vec::new(),
            due: None,
        };
        gtm.index_users();
        gtm.index_followers();
        gtm
    }

    /// Value of a 4-bit select field: eight of them in each register.
    fn select(registers: &[u32], n: usize) -> u32 {
        let word = registers.get(n / 8).copied().unwrap_or(0);
        field(word, 4 * (n as u32 & 7), 4)
    }
    fn tout_source(&self, n: usize) -> Option<Source> {
        let mux = self.connections.tout.get(n)?.as_ref()?;
        mux.select(Self::select(&self.state.tout, n))
    }
    fn adc_source(&self, n: usize) -> Option<Source> {
        let (unit, bit) = (n / ADC_TRIGGERS_PER_UNIT, n % ADC_TRIGGERS_PER_UNIT);
        let mux = self.connections.adc.get(n)?;
        mux.select(Self::select(&self.state.adc, unit * 16 + bit))
    }
    fn consumers(&self) -> usize {
        self.connections.tout.len() + self.connections.adc.len()
    }
    fn consumer_source(&self, user: usize) -> Option<Source> {
        match user.checked_sub(self.connections.tout.len()) {
            None => self.tout_source(user),
            Some(n) => self.adc_source(n),
        }
    }
    fn index_users(&mut self) {
        let mut users = vec![Vec::new(); self.state.levels.len()];
        for user in 0..self.consumers() {
            if let Some(Source::Output { channel, .. }) = self.consumer_source(user)
                && let Some(list) = users.get_mut(usize::from(channel))
            {
                list.push(user as u16);
            }
        }
        self.users = users;
    }
    fn source_level(&self, source: Source) -> bool {
        match source {
            Source::Output { channel, second } => self
                .state
                .levels
                .get(usize::from(channel))
                .is_some_and(|l| l[usize::from(second)]),
            Source::Low | Source::Reserved => false,
        }
    }
    /// Shows the level of a TOUT or of an ADC trigger.
    fn emit(&self, user: usize, ctx: &mut Ctx) {
        let Some(source) = self.consumer_source(user) else {
            return;
        };
        let level = self.source_level(source);
        match user.checked_sub(self.connections.tout.len()) {
            None => ctx.output(tout_port(user), Drive::strong(level)),
            Some(n) => ctx.push(Effect::Trigger {
                source: n as u16,
                level,
            }),
        }
    }
    fn emit_all(&self, ctx: &mut Ctx) {
        for user in 0..self.consumers() {
            self.emit(user, ctx);
        }
    }

    /// The dead time unit of an output channel, and the channel number in it.
    fn dtm_of(&self, n: usize) -> Option<(usize, usize)> {
        let toms = self.config.tom_channels();
        let (module, channel, first, count) = match n.checked_sub(toms) {
            None => (n / TOM_CHANNELS, n % TOM_CHANNELS, 0, self.config.tom_dtms),
            Some(n) => (
                n / ATOM_CHANNELS,
                n % ATOM_CHANNELS,
                2 * self.config.tom_dtms,
                self.config.atom_dtms,
            ),
        };
        (module < count && channel < 8).then(|| (first + 2 * module + channel / 4, channel % 4))
    }
    fn dtm_edges(&self, dtm: usize) -> Option<Divider> {
        let atom = dtm >= 2 * self.config.tom_dtms;
        let cluster = if atom {
            dtm / 2 - self.config.tom_dtms
        } else {
            dtm / 2
        };
        match self.state.dtms.get(dtm)?.clock(atom) {
            DtmClock::Cluster => match self.state.cluster(cluster) {
                0 => None,
                n => Some(Divider::every(0, n)),
            },
            DtmClock::Cmu(clock) => self.state.cmu_clock(clock),
        }
    }

    /// Brings the levels behind a channel up to date after its output may have changed.
    fn route(&mut self, n: usize, ctx: &mut Ctx) {
        let Some(slot) = self.state.outputs.get(n) else {
            return;
        };
        let pin = slot.channel.pin();
        let levels = match self.dtm_of(n) {
            None => [pin, !pin],
            Some((unit, channel)) => {
                let (edges, now) = (self.dtm_edges(unit), self.state.now);
                let Some(dtm) = self.state.dtms.get_mut(unit) else {
                    return;
                };
                dtm.input(channel, pin, now, |count| {
                    edges.map_or(NEVER, |e| e.tick_of(e.edges(now).saturating_add(count)))
                });
                dtm.outputs(channel)
            }
        };
        let Some(old) = self.state.levels.get_mut(n) else {
            return;
        };
        let changed = [old[0] != levels[0], old[1] != levels[1]];
        *old = levels;
        if changed == [false; 2] {
            return;
        }
        for &user in self.users.get(n).into_iter().flatten() {
            if let Some(Source::Output { second, .. }) = self.consumer_source(usize::from(user))
                && changed[usize::from(second)]
            {
                self.emit(usize::from(user), ctx);
            }
        }
    }
    fn route_dtm(&mut self, unit: usize, ctx: &mut Ctx) {
        for n in 0..self.state.outputs.len() {
            if self.dtm_of(n).is_some_and(|(u, _)| u == unit) {
                self.route(n, ctx);
            }
        }
    }

    fn line(&self, n: usize) -> IrqLine {
        match n.checked_sub(self.config.tom_channels()) {
            None => IrqLine(n as u16 / 2),
            Some(n) => IrqLine(FIRST_ATOM_LINE + n as u16 / 2),
        }
    }
    /// Two channels share a service request. Their level mode outputs are combined with OR.
    fn with_irq(&mut self, n: usize, ctx: &mut Ctx, change: impl FnOnce(&mut Irq) -> bool) {
        let partner = self.state.outputs.get(n ^ 1).is_some_and(|s| s.irq.level());
        let line = self.line(n);
        let Some(slot) = self.state.outputs.get_mut(n) else {
            return;
        };
        let before = slot.irq.level();
        let pulse = change(&mut slot.irq);
        if pulse || (slot.irq.level() && !before && !partner) {
            ctx.service(line);
        }
    }

    fn updates(&self, n: usize) -> bool {
        self.state.groups.get(n / 8).is_some_and(|g| g.updates(n))
    }
    /// The edges of a channel clock. A channel stops with its cluster.
    fn channel_clock(&self, n: usize) -> Option<Divider> {
        let cluster = match n.checked_sub(self.config.tom_channels()) {
            None => n / TOM_CHANNELS,
            Some(n) => n / ATOM_CHANNELS,
        };
        if self.state.cluster(cluster) == 0 {
            return None;
        }
        self.state
            .cmu_clock(self.state.outputs.get(n)?.channel.clock)
    }
    /// Counts a channel up to the current tick.
    fn sync(&mut self, n: usize, trigger: bool) -> Outcome {
        let (clock, update, now) = (self.channel_clock(n), self.updates(n), self.state.now);
        let Some(slot) = self.state.outputs.get_mut(n) else {
            return Outcome::default();
        };
        let edges = clock.map_or(slot.seen, |c| c.edges(now));
        let passed = edges.saturating_sub(slot.seen);
        slot.seen = edges;
        slot.channel.advance(passed, trigger, update)
    }
    /// Takes the selected clock into use.
    fn reclock(&mut self, n: usize) {
        let atom = n >= self.config.tom_channels();
        if let Some(slot) = self.state.outputs.get_mut(n) {
            let select = field(slot.channel.ctrl, 12, 3) as u8;
            slot.channel.clock = match select {
                _ if atom => CmuClock::Clk(select),
                0..=4 => CmuClock::Fx(select),
                _ => CmuClock::None,
            };
        }
        self.restart_edges(n);
    }
    fn restart_edges(&mut self, n: usize) {
        let edges = self.channel_clock(n).map_or(0, |c| c.edges(self.state.now));
        if let Some(slot) = self.state.outputs.get_mut(n) {
            slot.seen = edges;
        }
    }
    /// Finds the next match of a channel again.
    fn plan(&mut self, n: usize) {
        let (clock, update) = (self.channel_clock(n), self.updates(n));
        if let Some(slot) = self.state.outputs.get_mut(n) {
            slot.next = match (clock, slot.channel.steps(update)) {
                (None, _) | (_, NEVER) => NEVER,
                (Some(clock), steps) => clock.tick_of(slot.seen.saturating_add(steps)),
            };
        }
    }

    /// Changes a channel between two clock edges.
    fn modify(&mut self, n: usize, ctx: &mut Ctx, change: impl FnOnce(&mut OutputSlot) -> Outcome) {
        self.sync(n, false);
        let Some(slot) = self.state.outputs.get_mut(n) else {
            return;
        };
        if change(slot).clock {
            self.reclock(n);
        }
        self.plan(n);
        self.route(n, ctx);
    }
    /// A host, time base or internal trigger of a group of eight channels.
    fn trigger_group(&mut self, g: usize, ctx: &mut Ctx) {
        for n in 8 * g..8 * g + 8 {
            let Some(strobe) = self.state.groups.get(g).map(|group| group.strobe(n)) else {
                return;
            };
            self.modify(n, ctx, |slot| {
                let c = &mut slot.channel;
                match strobe.channel {
                    1 => c.enable(false),
                    2 => c.enable(true),
                    _ => {}
                }
                match strobe.output {
                    1 => c.output_enabled = false,
                    2 => c.output_enabled = true,
                    _ => {}
                }
                if strobe.force {
                    c.force(strobe.reset_counter)
                } else {
                    if strobe.reset_counter {
                        c.reset_counter();
                    }
                    Outcome::default()
                }
            });
        }
    }
    fn time_trigger(&self, g: usize) -> Option<u64> {
        let (base, value) = self.state.groups.get(g)?.time_trigger()?;
        let s = &self.state;
        s.tbu.when(base, value, s.now, &s.cmu, s.cluster(0))
    }

    /// The next tick at which anything happens by itself.
    fn next(&self) -> u64 {
        let outputs = self.state.outputs.iter().map(|s| s.next);
        let dtms = self.state.dtms.iter().map(Dtm::next);
        let groups = (0..self.state.groups.len()).filter_map(|g| self.time_trigger(g));
        let tims = self.state.tims.iter().map(TimModule::next);
        outputs
            .chain(dtms)
            .chain(groups)
            .chain(tims)
            .min()
            .unwrap_or(NEVER)
    }
    /// Purpose: Give the result of `next` without a search through all channels each time.
    /// Constraints: Everything that can move a match has to clear or correct `due`.
    /// Requirements: None
    /// Plans: 35@plans/20270101_154421_faster-gtm.md
    fn due(&mut self) -> u64 {
        let due = self.due.unwrap_or_else(|| self.next());
        debug_assert_eq!(due, self.next(), "a match moved unseen");
        self.due = Some(due);
        due
    }
    /// Does all matches up to `tick`. The result tells whether there was one.
    fn advance(&mut self, tick: u64, ctx: &mut Ctx) -> bool {
        let mut any = false;
        loop {
            let next = self.due();
            if next > tick {
                break;
            }
            self.matches(next, ctx);
            any = true;
        }
        self.state.now = tick;
        any
    }
    fn matches(&mut self, tick: u64, ctx: &mut Ctx) {
        self.due = None;
        let timed: Vec<usize> = (0..self.state.groups.len())
            .filter(|&g| self.time_trigger(g) == Some(tick))
            .collect();
        self.state.now = tick;
        for unit in 0..self.state.dtms.len() {
            if self.state.dtms[unit].next() <= tick {
                self.state.dtms[unit].advance(tick);
                self.route_dtm(unit, ctx);
            }
        }
        let mut groups = self.chain(tick, ctx);
        for g in timed {
            self.state.groups[g].time_triggered();
            groups |= 1 << g;
        }
        for g in 0..self.state.groups.len() {
            if groups >> g & 1 != 0 {
                self.trigger_group(g, ctx);
            }
        }
        self.refresh_aux(ctx);
        self.fire_tims(ctx);
    }
    /// Handles the channels in the order of the trigger chain, which goes through all TOMs and
    /// through all ATOMs. The result is the set of groups that a trigger output activates.
    fn chain(&mut self, tick: u64, ctx: &mut Ctx) -> u64 {
        let mut groups = 0;
        let mut trigger = false;
        for n in 0..self.state.outputs.len() {
            if n == self.config.tom_channels() {
                trigger = false;
            }
            let mut own = false;
            if trigger || self.state.outputs[n].next <= tick {
                let outcome = self.sync(n, trigger);
                if outcome.clock {
                    self.reclock(n);
                }
                self.plan(n);
                own = outcome.trigger;
                if outcome.flags != 0 {
                    self.with_irq(n, ctx, |irq| irq.raise(outcome.flags));
                }
                self.route(n, ctx);
            }
            if self.state.outputs[n].channel.sources_trigger() {
                trigger = own;
            }
            if trigger && self.state.groups[n / 8].triggered_by(n) {
                groups |= 1 << (n / 8);
            }
        }
        groups
    }

    fn catch_up(&mut self, now: SimTime, ctx: &mut Ctx) -> bool {
        let tick = self.state.time.tick(now);
        self.advance(tick, ctx)
    }
    fn arm(&mut self, ctx: &mut Ctx) {
        let next = self.due();
        self.state.time.arm(next, ctx);
    }
    /// Changes the clock tree. All counters keep their values.
    fn with_clocks<R>(&mut self, change: impl FnOnce(&mut State) -> R) -> R {
        for n in 0..self.state.outputs.len() {
            self.sync(n, false);
        }
        let s = &mut self.state;
        s.sync_tims();
        s.tbu.sync(s.now, &s.cmu, s.cluster(0));
        let result = change(s);
        let divider = s.cluster(0);
        s.tbu.restart(s.now, &s.cmu, divider);
        s.restart_tims();
        for n in 0..self.state.outputs.len() {
            self.restart_edges(n);
            self.plan(n);
        }
        result
    }
    fn gate(&mut self, ctx: &mut Ctx) {
        self.due = None;
        let s = &mut self.state;
        s.time.set_source(ctx.now(), s.rate);
        s.time.set_running(ctx.now(), s.kernel.clocked());
        self.refresh_tims(ctx);
    }
    /// A kernel reset. `full` also resets the bus interface.
    fn clear(&mut self, full: bool, ctx: &mut Ctx) {
        let old = self.state.clone();
        self.state = State::new(self.config, &self.connections);
        self.state.time = old.time;
        self.state.rate = old.rate;
        self.state.now = old.now;
        self.state.inputs = old.inputs;
        if !full {
            self.state.kernel = old.kernel;
        }
        self.index_users();
        self.index_followers();
        for n in 0..self.state.outputs.len() {
            self.restart_edges(n);
        }
        self.gate(ctx);
        self.emit_all(ctx);
    }
}

/// The device definitions write `TOM0_1` for the request at SRC_GTMTOM01. `TOM0SR1` is the same.
fn numbered(name: &str, kind: &str) -> Option<(usize, usize)> {
    let rest = name.strip_prefix(kind)?;
    let (module, line) = rest.split_once('_').or_else(|| rest.split_once("SR"))?;
    Some((module.parse().ok()?, line.parse().ok()?))
}

impl Peripheral for Gtm {
    /// `TOUT<n>`, `TIN<n>`, a pad name as in the TIMINSEL tables (`P02.0`), or the name of an
    /// internal input there (`PDOUT1`).
    fn port(&self, name: &str) -> Option<Port> {
        self.connections.port(name)
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        let line = |(module, line): (usize, usize), modules, lines, first: u16| {
            (module < modules && line < lines)
                .then(|| IrqLine(first + (module * lines + line) as u16))
        };
        if let Some(n) = numbered(name, "TOM") {
            return line(n, self.config.toms, TOM_CHANNELS / 2, 0);
        }
        if let Some(n) = numbered(name, "ATOM") {
            return line(n, self.config.atoms, ATOM_CHANNELS / 2, FIRST_ATOM_LINE);
        }
        let tim = numbered(name, "TIM")?;
        line(tim, self.config.tims, config::TIM_CHANNELS, FIRST_TIM_LINE)
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Gtm]
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        let now = ctx.now();
        self.state.now = self.state.now.max(self.state.time.tick(now));
        self.clear(kind != ResetKind::Module, ctx);
        self.arm(ctx);
    }
    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        // Without a match the wake-up stays where it is.
        if self.catch_up(ctx.now(), ctx) {
            self.arm(ctx);
        }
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
        self.catch_up(ctx.now(), ctx);
        self.due = None;
        let result = self.store_register(offset, width, data, ctx);
        self.refresh_aux(ctx);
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
            self.catch_up(ctx.now(), ctx);
            self.arm(ctx);
        }
    }
    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        if clock == Clock::Gtm {
            self.catch_up(ctx.now(), ctx);
            self.state.rate = rate;
            self.gate(ctx);
            self.arm(ctx);
        }
    }
    fn input(&mut self, port: Port, level: Logic, ctx: &mut Ctx) {
        let index = port.0.checked_sub(FIRST_INPUT).map(usize::from);
        let input = index.and_then(|n| self.state.inputs.get_mut(n));
        let (Some(input), Some(high)) = (input, level.known()) else {
            return;
        };
        if *input != high {
            *input = high;
            let before = self.due;
            self.catch_up(ctx.now(), ctx);
            self.refresh_followers(usize::from(port.0 - FIRST_INPUT), ctx);
            if before.is_none() || self.due != before {
                self.arm(ctx);
            }
        }
    }
    /// The sink numbers are the numbers of the input ports.
    fn trigger(&mut self, sink: u16, level: bool, ctx: &mut Ctx) {
        self.input(Port(sink), Logic::from_bool(level), ctx);
    }
    fn capabilities(&self) -> Vec<Capability> {
        CAPABILITIES
            .iter()
            .map(|(feature, status, note)| Capability {
                feature: format!("GTM {feature}"),
                status: *status,
                note: (*note).into(),
            })
            .collect()
    }
    fn save(&self) -> Vec<u8> {
        save(&self.state)
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        let state: State = load(state)?;
        let own = &self.state;
        let same = state.outputs.len() == own.outputs.len()
            && state.groups.len() == own.groups.len()
            && state.dtms.len() == own.dtms.len()
            && state.levels.len() == own.levels.len()
            && state.tims.len() == own.tims.len()
            && state.inputs.len() == own.inputs.len();
        if !same {
            return Err(StateError("state of another device".into()));
        }
        self.state = state;
        self.due = None;
        self.index_users();
        self.index_followers();
        Ok(())
    }
}

const MODELED: CapabilityStatus = CapabilityStatus::Modeled;
const PARTIAL: CapabilityStatus = CapabilityStatus::Partial;
const UNSUPPORTED: CapabilityStatus = CapabilityStatus::Unsupported;

const CAPABILITIES: &[(&str, CapabilityStatus, &str)] = &[
    (
        "CMU",
        PARTIAL,
        "CLK0 to CLK7 and FXCLK. Not the DPLL clocks, nor the ECLK outputs. Family manual not available locally.",
    ),
    (
        "TOM and ATOM in PWM mode",
        PARTIAL,
        "Up, up and down, one-shot, trigger chain, global control. CCU0TC in the up and down mode at the peak only. Not the external triggers from a TIM, gated counting, bit reversal and the SR0 trigger output. Family manual not available locally.",
    ),
    (
        "TBU",
        PARTIAL,
        "TS0 to TS2 as free-running counters. Not the angle clock and channel 3.",
    ),
    (
        "DTM",
        PARTIAL,
        "Dead time, polarity, constant level, swap, immediate update. Not shut-off, phase shift and special functions.",
    ),
    (
        "TIM",
        PARTIAL,
        "TPWM, TPIM, TIEM and TIPM with filter, timeout and AUX_IN. Not TBCM, TGPS, TSSM, external capture and the ARU. Family manual not available locally.",
    ),
    (
        "ATOM modes SOMC, SOMS and SOMB",
        UNSUPPORTED,
        "Selecting one is reported as unsupported.",
    ),
    (
        "TOUTSEL, TIMINSEL, ADCTRIG",
        MODELED,
        "Tables of the device appendix.",
    ),
    (
        "bridge, access enable",
        PARTIAL,
        "Registers are stored. The AEI bridge has no delay, and access rights of masters are not checked.",
    ),
    (
        "ARU, BRC, MCS, PSM, DPLL, MAP, SPE, CMP, MON",
        UNSUPPORTED,
        "An access is reported as unsupported.",
    ),
];

/// A flag of GTM_CTRL that blocks software reset and forced interrupts.
fn protected(ctrl: u32) -> bool {
    bit(ctrl, 0)
}
