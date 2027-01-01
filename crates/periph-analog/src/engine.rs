//! Arbitration, conversions and events of the converter groups.
//!
//! Conventions, where no local source gives the behavior:
//! - Of two requests with the same priority the lower queue number wins.
//! - Code `k` covers inputs from `k` up to `k + 1` LSB. Offset, gain and noise errors are not
//!   modeled. The input counts at the end of the sample phase, also with noise reduction.
//! - A result equal to a boundary is inside the band.
//! - Turning a converter off drops its running conversion.
use crate::{
    Evadc,
    bits::{bit, field, flag},
    config::EvadcConfig,
    group::{Awake, Calibration, Conversion, Group, QUEUES, node_pointer},
    names,
    queue::{Entry, edge_matches},
    results::Converted,
    timing::{Countdown, group_phases},
};
use sim_periph::{Ctx, IrqLine, Token};

/// Wake-up times tWU of the data sheet, upper limits, in picoseconds.
const WAKE_SLOW: u64 = 3_000_000;
const WAKE_FAST: u64 = 200_000;

const FULL_SCALE: i128 = 1 << 12;

/// Events of group `index`.
pub const CONVERSION: u32 = 0;
pub const CALIBRATION: u32 = 1;
pub const WAKE: u32 = 2;
pub const fn group_token(index: usize, event: u32) -> Token {
    Token(index as u32 * 4 + event)
}

/// The 12-bit code for `input` and a positive `reference`.
pub fn convert(input: i64, reference: i64) -> u16 {
    let code = i128::from(input.max(0)) * FULL_SCALE / i128::from(reference.max(1));
    code.min(FULL_SCALE - 1) as u16
}

/// What the converter sees at the end of a sample phase. `None` is an input that nothing drives.
fn sampled(
    config: &EvadcConfig,
    test: u32,
    index: usize,
    group: &Group,
    c: &Conversion,
) -> Option<u16> {
    let static_config = &config.groups[index];
    let control = group.channel_control(c.channel);
    let pulled = match (c.entry.pull_up(), c.entry.pull_down()) {
        (true, false) => Some(config.supply),
        (false, true) => Some(0),
        _ => None,
    };
    let precharged = (bit(control, 30) && field(control, 28, 2) == 1).then_some(0);
    let input = match c.input {
        n if n < static_config.channels => group.pins[usize::from(n)].or(pulled).or(precharged)?,
        24 => {
            let enabled = bit(test, static_config.number.into());
            match c.entry.diagnostics().filter(|_| enabled)? {
                0 => config.supply,
                1 => 0,
                2 => config.supply / 2,
                _ => config.supply * 2 / 3,
            }
        }
        29 => config.vddk,
        30 => 0,
        31 => config.reference,
        _ => return None,
    };
    let fixed = c.input < 16 && bit(static_config.fixed_reference.into(), c.input.into());
    let reference = if bit(control, 11) && !fixed {
        group.pins[0]?
    } else {
        config.reference
    };
    Some(convert(input, reference))
}

impl Evadc {
    pub(crate) fn index(&self, number: u8) -> Option<usize> {
        self.config.groups.iter().position(|g| g.number == number)
    }
    /// The synchronization master of a group, if it has one.
    fn master(&self, index: usize) -> Option<usize> {
        let select = field(self.state.groups[index].synctr, 0, 2) as usize;
        let number = (*self.config.groups[index]
            .masters
            .get(select.checked_sub(1)?)?)?;
        self.index(number)
    }
    fn followers(&self, index: usize) -> Vec<usize> {
        (0..self.state.groups.len())
            .filter(|&i| self.master(i) == Some(index))
            .collect()
    }

    /// Raises a service request. Some are also trigger inputs M, N and O of the groups.
    pub(crate) fn service(&mut self, line: IrqLine, ctx: &mut Ctx) {
        ctx.service(line);
        for index in 0..self.state.groups.len() {
            let number = self.config.groups[index].number;
            let input = [
                names::group_request(number, 1),
                names::common_request(0, 1),
                names::common_request(1, 1),
            ]
            .iter()
            .position(|&l| l == line);
            if let Some(input) = input {
                for queue in &mut self.state.groups[index].queues {
                    let listens = queue.trigger_source() == 0
                        && queue.trigger_mode() != 0
                        && usize::from(queue.trigger_input()) == 12 + input;
                    if listens {
                        queue.external_trigger();
                    }
                }
            }
        }
    }
    /// Raises the service request that a node pointer of a group selects.
    pub(crate) fn notify(&mut self, index: usize, pointer: u32, ctx: &mut Ctx) {
        let number = self.config.groups[index].number;
        match pointer as u8 {
            n @ 0..4 => self.service(names::group_request(number, n), ctx),
            n @ 4..8 => self.service(names::common_request(number & 1, n - 4), ctx),
            _ => {}
        }
    }

    /// ANONC of a group, or of its master.
    pub(crate) fn wanted_mode(&self, index: usize) -> u32 {
        let source = self.master(index).unwrap_or(index);
        self.state.groups[source].requested_mode
    }
    /// Applies the wanted modes to the converters.
    pub(crate) fn update_modes(&mut self, ctx: &mut Ctx) {
        self.active = 0;
        for index in 0..self.state.groups.len() {
            let mode = self.wanted_mode(index);
            self.active |= flag(mode != 0, index as u32);
            let group = &mut self.state.groups[index];
            let before = std::mem::replace(&mut group.mode, mode);
            if before == mode {
                continue;
            }
            match (before, mode) {
                (_, 0) => {
                    group.running = None;
                    group.calibration = Calibration::Idle;
                    group.awake = Awake::No;
                }
                (0, _) => self.wake(index, WAKE_SLOW, ctx),
                (1, 3) if group.awake != Awake::Yes => self.wake(index, WAKE_SLOW, ctx),
                (2, 3) if group.awake != Awake::Yes => self.wake(index, WAKE_FAST, ctx),
                _ => {}
            }
        }
    }
    fn wake(&mut self, index: usize, ps: u64, ctx: &mut Ctx) {
        if let Ok(at) = ctx.now().after(ps) {
            self.state.groups[index].awake = Awake::Until(at);
            ctx.schedule(at, group_token(index, WAKE));
        }
    }
    /// Whether the converter is ready. A converter in standby starts to wake up.
    fn ready(&mut self, index: usize, ctx: &mut Ctx) -> bool {
        let group = &self.state.groups[index];
        match (group.awake, group.mode) {
            (Awake::Yes, _) => true,
            (Awake::No, 2) => {
                self.wake(index, WAKE_FAST, ctx);
                false
            }
            (Awake::No, 1 | 3) => {
                self.wake(index, WAKE_SLOW, ctx);
                false
            }
            _ => false,
        }
    }
    pub(crate) fn woken(&mut self, index: usize, ctx: &Ctx) {
        let group = &mut self.state.groups[index];
        if matches!(group.awake, Awake::Until(at) if at <= ctx.now()) {
            group.awake = Awake::Yes;
        }
    }

    /// Starts whatever can start now in each group.
    pub(crate) fn arbitrate(&mut self, ctx: &mut Ctx) {
        if self.rate().is_none() || self.state.suspended() {
            return;
        }
        let mut left = self.active;
        while left != 0 {
            self.arbitrate_group(left.trailing_zeros() as usize, ctx);
            left &= left - 1;
        }
    }
    fn arbitrate_group(&mut self, index: usize, ctx: &mut Ctx) {
        let group = &self.state.groups[index];
        match group.calibration {
            Calibration::Running(_) => return,
            Calibration::Pending => {
                if group.running.is_none() && self.ready(index, ctx) {
                    self.calibrate(index, ctx);
                }
                return;
            }
            Calibration::Idle => {}
        }
        let idle = group.running.is_none();
        let winner = if self.yields_to_master(index) {
            None
        } else {
            self.winner(index)
        };
        let Some((queue, entry)) = winner else {
            let group = &mut self.state.groups[index];
            if idle
                && matches!(group.mode, 1 | 2)
                && group.awake == Awake::Yes
                && !self.is_follower(index)
            {
                self.state.groups[index].awake = Awake::No;
            }
            return;
        };
        if let Some(running) = group.running {
            let own = group.priority(usize::from(running.source));
            if group.priority(queue) <= own || !group.cancels(queue) {
                return;
            }
        }
        let synchronized = bit(group.channel_control(entry.channel()), 10);
        let followers = if synchronized {
            self.followers(index)
        } else {
            Vec::new()
        };
        let mut ready = self.ready(index, ctx);
        for &follower in &followers {
            ready &= self.ready(follower, ctx);
            let f = &self.state.groups[follower];
            ready &=
                f.calibration == Calibration::Idle && f.running.is_none_or(|c| c.follower && !idle);
        }
        if !ready {
            return;
        }
        self.cancel(index);
        self.state.groups[index].queues[queue].take();
        for unit in std::iter::once(index).chain(followers) {
            self.start(unit, queue, entry, unit != index, ctx);
        }
    }
    /// Purpose: Let a follower serve its own queues, but never in place of its master.
    /// Rationale: A synchronized request waits until each follower is idle. A follower whose
    /// queue refills itself would be busy again at once, and the master would wait forever.
    /// Assumptions: A synchronized conversion is not cancelled by a request of the follower, and
    /// a waiting one goes first. The family manual is not available locally.
    /// Requirements: None
    /// Plans: None
    /// Reference: ADC_Filtering_1_KIT_TC397_TFT, AURIX_code_examples: groups 1 and 2 follow
    /// group 0 and convert the channels of their own queues
    fn yields_to_master(&self, index: usize) -> bool {
        let Some(master) = self.master(index) else {
            return false;
        };
        if self.state.groups[index].running.is_some_and(|c| c.follower) {
            return true;
        }
        let group = &self.state.groups[master];
        group.mode != 0
            && group.running.is_none()
            && self
                .winner(master)
                .is_some_and(|(_, e)| bit(group.channel_control(e.channel()), 10))
    }
    fn is_follower(&self, index: usize) -> bool {
        self.master(index).is_some()
    }
    /// The enabled request with the highest priority.
    fn winner(&self, index: usize) -> Option<(usize, Entry)> {
        let group = &self.state.groups[index];
        (0..QUEUES)
            .filter(|&q| group.slot_enabled(q))
            .filter_map(|q| Some((q, group.queues[q].request(group.gate(q))?)))
            .filter(|&(q, entry)| !self.waits_for_read(group, q, entry.channel()))
            .max_by_key(|&(q, _)| (group.priority(q), QUEUES - q))
    }
    fn waits_for_read(&self, group: &Group, queue: usize, channel: u8) -> bool {
        if group.uses_global_result(channel) {
            bit(self.state.global.rcr, 24) && self.state.global.result.valid()
        } else {
            group.results.blocks(group.result_register(queue, channel))
        }
    }
    /// Cancels the running conversion of a group and of the groups that follow it.
    fn cancel(&mut self, index: usize) {
        let group = &mut self.state.groups[index];
        if let Some(c) = group.running.take() {
            group.queues[usize::from(c.source)].cancelled(c.entry);
            for follower in self.followers(index) {
                let running = &mut self.state.groups[follower].running;
                if running.is_some_and(|c| c.follower) {
                    *running = None;
                }
            }
        }
    }
    fn calibrate(&mut self, index: usize, ctx: &mut Ctx) {
        let rate = self.rate();
        let group = &mut self.state.groups[index];
        let divider = crate::timing::divider(field(group.ancfg, 20, 5));
        let mut clock = Countdown::new(self.config.calibration_cycles.saturating_mul(divider));
        if let Some(at) = clock.run(ctx.now(), rate) {
            ctx.schedule(at, group_token(index, CALIBRATION));
        }
        group.calibration = Calibration::Running(clock);
    }
    pub(crate) fn calibrated(&mut self, index: usize) {
        let group = &mut self.state.groups[index];
        if matches!(group.calibration, Calibration::Running(_)) {
            group.calibration = Calibration::Idle;
        }
    }

    fn start(&mut self, index: usize, queue: usize, entry: Entry, follower: bool, ctx: &mut Ctx) {
        let static_config = &self.config.groups[index];
        let rate = self.rate();
        let group = &mut self.state.groups[index];
        let channel = entry.channel();
        let control = group.channel_control(channel);
        if channel >= static_config.channels {
            let number = static_config.number;
            ctx.unsupported(format!(
                "EVADC G{number}: request for channel {channel} without CHCTR"
            ));
            return;
        }
        if field(control, 12, 4) != 0 {
            let number = static_config.number;
            ctx.unsupported(format!(
                "EVADC G{number}CHCTR{channel}: fast compare mode (BNDSELX)"
            ));
            return;
        }
        let class = match field(control, 0, 2) {
            n @ 0..2 => group.classes[n as usize],
            n => self.state.global.classes[(n & 1) as usize],
        };
        let plan = group.emux.plan(channel);
        // STCE and CME have the layout of STCS and CMS in the upper half.
        let class = match plan {
            Some((_, true)) => class >> 16,
            _ => class,
        };
        let phases = group_phases(group.ancfg, field(class, 0, 5), field(class, 8, 2));
        if plan.is_some() {
            group.emux.advance();
            self.stale = true;
        }
        let mut clock = Countdown::new(phases.sample);
        if let Some(at) = clock.run(ctx.now(), rate) {
            ctx.schedule(at, group_token(index, CONVERSION));
        }
        group.last = (channel, queue as u8);
        group.running = Some(Conversion {
            source: queue as u8,
            entry,
            channel,
            input: group.aliased(channel),
            clock,
            convert: phases.convert,
            code: None,
            follower,
            emux: plan.map(|(setting, _)| setting),
        });
    }

    /// The sample phase or the whole conversion ends.
    pub(crate) fn conversion_event(&mut self, index: usize, ctx: &mut Ctx) {
        let rate = self.rate();
        let group = &self.state.groups[index];
        let Some(mut c) = group.running else {
            return;
        };
        if c.code.is_some() {
            self.finish(index, c, ctx);
            return;
        }
        let code = sampled(
            &self.config,
            self.state.global.test_enable,
            index,
            group,
            &c,
        );
        if code.is_none() {
            let number = self.config.groups[index].number;
            self.state
                .floating
                .insert(names::group_input(number, c.input).0);
        }
        c.code = Some(code.unwrap_or(0));
        c.clock = Countdown::new(c.convert);
        if let Some(at) = c.clock.run(ctx.now(), rate) {
            ctx.schedule(at, group_token(index, CONVERSION));
        }
        self.state.groups[index].running = Some(c);
    }

    fn finish(&mut self, index: usize, c: Conversion, ctx: &mut Ctx) {
        let code = c.code.unwrap_or(0);
        let number = self.config.groups[index].number;
        let group = &mut self.state.groups[index];
        group.running = None;
        let control = group.channel_control(c.channel);

        if self.limit_event(index, control, code) {
            self.channel_event(index, c.channel.into(), ctx);
        }

        let group = &mut self.state.groups[index];
        let converted = Converted {
            value: if bit(control, 21) { code << 4 } else { code },
            channel: c.channel,
            emux: c.emux.unwrap_or(0),
            source: c.source,
            group: number,
        };
        if group.uses_global_result(c.channel) {
            let global = &mut self.state.global;
            global
                .result
                .accumulate(converted, field(global.rcr, 16, 4) as u8);
            if global.result.valid() {
                self.global_event(bit(self.state.global.rcr, 31), ctx);
            }
        } else {
            let register = group.result_register(usize::from(c.source), c.channel);
            let arrived = group.results.store(register, converted);
            self.result_events(index, arrived, ctx);
        }

        let group = &mut self.state.groups[index];
        let queue = usize::from(c.source);
        let continues = c.emux.is_some_and(|s| group.emux.continues(c.channel, s));
        if continues && !c.follower {
            group.queues[queue].repeat(c.entry);
        } else if c.entry.source_event() && !c.follower {
            self.source_event(index, queue as u32, ctx);
        }
    }

    fn limit_event(&self, index: usize, control: u32, code: u16) -> bool {
        let boundary = |select: u32| {
            let word = match select {
                0 | 1 => self.state.groups[index].bound,
                _ => self.state.global.bound,
            };
            field(word, 16 * (select & 1), 12)
        };
        let band = boundary(field(control, 4, 2))..=boundary(field(control, 6, 2));
        match field(control, 8, 2) {
            0 => false,
            1 => band.contains(&code.into()),
            2 => !band.contains(&code.into()),
            _ => true,
        }
    }
    pub(crate) fn channel_event(&mut self, index: usize, channel: u32, ctx: &mut Ctx) {
        let group = &mut self.state.groups[index];
        group.channel_flags |= 1 << channel;
        let pointer = node_pointer(&group.channel_nodes, channel);
        self.notify(index, pointer, ctx);
    }
    /// `arrived` has one bit for each result register with a new valid result.
    pub(crate) fn result_events(&mut self, index: usize, arrived: u32, ctx: &mut Ctx) {
        for register in (0..16).filter(|&r| bit(arrived, r)) {
            let group = &mut self.state.groups[index];
            let enabled = bit(group.results.control(register as u8), 31);
            self.result_event(index, register, enabled, ctx);
        }
        if bit(arrived, 15) {
            let number = self.config.groups[index].number;
            let value = self.state.groups[index].results.register(15).value();
            self.forward_reference(number, value, ctx);
        }
    }
    pub(crate) fn result_event(
        &mut self,
        index: usize,
        register: u32,
        service: bool,
        ctx: &mut Ctx,
    ) {
        let group = &mut self.state.groups[index];
        group.result_flags |= 1 << register;
        if service {
            let pointer = node_pointer(&group.result_nodes, register);
            self.notify(index, pointer, ctx);
        }
    }
    pub(crate) fn global_event(&mut self, service: bool, ctx: &mut Ctx) {
        self.state.global.event = true;
        if let (true, n @ 0..8) = (service, field(self.state.global.nodes, 16, 4) as u8) {
            self.service(names::common_request(n / 4, n % 4), ctx);
        }
    }
    /// The end of a queue entry with ENSI. It can trigger the same queue of the next group.
    pub(crate) fn source_event(&mut self, index: usize, queue: u32, ctx: &mut Ctx) {
        let group = &mut self.state.groups[index];
        group.source_flags |= 1 << queue;
        let pointer = field(group.source_nodes, 4 * queue, 4);
        self.notify(index, pointer, ctx);
        let number = self.config.groups[index].number;
        let primary = number < 8;
        // The chain runs up through the groups of one kind and wraps around at the highest.
        let same_kind = |g: &u8| (*g < 8) == primary;
        let numbers: Vec<u8> = self.config.groups.iter().map(|g| g.number).collect();
        let highest = numbers.iter().copied().filter(same_kind).max() == Some(number);
        for (target, n) in numbers.into_iter().enumerate() {
            let Some(q) = self.state.groups[target].queues.get_mut(queue as usize) else {
                continue;
            };
            let linked = match q.trigger_source() {
                1 => n == number + 1,
                2 => same_kind(&n) && highest,
                _ => false,
            };
            if linked && q.trigger_mode() != 0 {
                q.external_trigger();
            }
        }
    }

    /// A gate or trigger input of a group changes.
    pub(crate) fn digital_input(&mut self, index: usize, gate: bool, input: u8, level: bool) {
        let group = &mut self.state.groups[index];
        let before: [bool; QUEUES] = std::array::from_fn(|q| group.trigger_level(q));
        let levels = if gate {
            &mut group.gates
        } else {
            &mut group.triggers
        };
        *levels = *levels & !(1 << input) | u16::from(level) << input;
        for (q, before) in before.into_iter().enumerate() {
            let after = group.trigger_level(q);
            let queue = &mut group.queues[q];
            if queue.trigger_source() == 0 && edge_matches(queue.trigger_mode(), before, after) {
                queue.external_trigger();
            }
        }
    }
}
