//! The MCMCAN module: module registers, message RAM, nodes, pins and service requests.

mod counters;
mod fifo;
mod layout;
mod node;
mod ram;
mod rx;
mod tx;

use crate::pace::Pacer;
use crate::state;
use layout::{NODE_SIZE, TTCAN, bit, bits, merge};
use node::{Env, Fault, Node};
use ram::MessageRam;
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use sim_nets::{Drive, Logic};
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError,
    Token,
};
use tricore_memory::{Access, BusError, BusErrorKind, Width};

/// Nodes in one module.
pub const NODES: usize = 4;
/// Receive inputs A to H of one node.
const INPUTS: usize = 8;
const FIRST_RX_PORT: usize = 16;
/// Timer tokens of one node: protocol engine, timestamp wrap, timeout.
const TIMERS: usize = 3;

const CLC: u32 = 0x8000;
const ID: u32 = 0x8008;
const MCR: u32 = 0x8030;
const BUFADR: u32 = 0x8034;
const MECR: u32 = 0x8040;
const MESTAT: u32 = 0x8044;
const ACCENCTR0: u32 = 0x80DC;
const OCS: u32 = 0x80E8;
const KRSTCLR: u32 = 0x80EC;
const KRST1: u32 = 0x80F0;
const KRST0: u32 = 0x80F4;
const ACCEN0: u32 = 0x80FC;
const NODE_BASE: u32 = 0x8100;
const NODE_END: u32 = NODE_BASE + NODES as u32 * NODE_SIZE;

/// MCR bits.
const RINIT: u32 = 1 << 29;
const CHANGE: u32 = 3 << 30;

/// What differs between the modules of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McmcanConfig {
    /// Module number, the first digit of the signal names.
    pub index: u8,
    /// Message RAM in bytes.
    pub ram_size: u32,
    /// Node 0 has the TTCAN registers.
    pub has_ttcan: bool,
}

impl McmcanConfig {
    /// Reference: infineon-aurix-tc37x-usermanual-en.pdf, chapter 38 (RAM and TTCAN per module)
    pub fn new(index: u8, has_ttcan: bool) -> Self {
        McmcanConfig {
            index,
            ram_size: if index == 0 { 0x8000 } else { 0x4000 },
            has_ttcan,
        }
    }
}

/// Registers of the module outside the nodes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Control {
    disabled: bool,
    sleep_ignored: bool,
    mcr: u32,
    ocs: u32,
    krst0: bool,
    krst1: bool,
    reset_done: bool,
    accenctr: u32,
    accen: u32,
}

impl Default for Control {
    fn default() -> Self {
        Control {
            disabled: true,
            sleep_ignored: false,
            mcr: 0,
            ocs: 0,
            krst0: false,
            krst1: false,
            reset_done: false,
            accenctr: u32::MAX,
            accen: u32::MAX,
        }
    }
}

/// Purpose: The MCMCAN module of TC3xx with real bits on its transmit and receive pins.
/// Rationale: Frames exist only as levels, so the pad configuration, a cut wire, a short and the
/// bit timing act as on hardware. A quiet bus has no events.
/// Assumptions: The TC3xx family manual and the Bosch M_CAN user's manual are not available
/// locally. Behavior that iLLD does not show comes from knowledge of M_CAN; the capability notes
/// name these areas. The message RAM initialization ends at once.
/// Constraints: The CAN clock is one rate for all nodes. Access rights are stored, not enforced.
/// Requirements: None
/// Plans: 77@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD Infra/Sfr/TC37x/IfxCan_reg.h and IfxCan_regdef.h, Can/Std/IfxCan.c
/// Reference: infineon-aurix-tc37x-usermanual-en.pdf, chapter 38
#[derive(Clone, Debug)]
pub struct Mcmcan {
    config: McmcanConfig,
    state: State,
    /// Nodes whose pin and timers may have changed since the last `update`.
    touched: [bool; NODES],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    control: Control,
    ram: MessageRam,
    nodes: [Node; NODES],
    pacer: Pacer,
    clock: Option<Rate>,
    /// Levels of the receive pins. `true` is recessive.
    inputs: [[bool; INPUTS]; NODES],
    /// Levels of the transmit pins as last reported.
    outputs: [bool; NODES],
    timers: [[Option<SimTime>; TIMERS]; NODES],
    now: SimTime,
}

/// A register word and the bits of it that an access touches.
fn split(offset: u32, width: Width) -> Option<(u32, u32, u32)> {
    let shift = offset % 4 * 8;
    let fits = width.bytes() <= 4 && offset.is_multiple_of(width.bytes());
    fits.then(|| (offset & !3, shift, (width.mask() as u32) << shift))
}

fn unsupported(what: &str) -> Fault {
    Fault::Unsupported(what.into())
}

impl Mcmcan {
    pub fn new(config: McmcanConfig) -> Self {
        Mcmcan {
            config,
            touched: [true; NODES],
            state: State {
                control: Control::default(),
                ram: MessageRam::new(config.ram_size),
                nodes: Default::default(),
                pacer: Pacer::default(),
                clock: None,
                inputs: [[true; INPUTS]; NODES],
                outputs: [true; NODES],
                timers: Default::default(),
                now: SimTime::from_ps(0),
            },
        }
    }

    fn has_register(&self, word: u32) -> bool {
        !matches!(word, BUFADR | MECR | MESTAT) || self.config.index == 0
    }

    /// The name of a TTCAN register of this module.
    fn ttcan(&self, word: u32) -> Option<&'static str> {
        let offset = word.checked_sub(NODE_BASE)?;
        let register = TTCAN.iter().find(|r| r.0 == offset)?;
        self.config.has_ttcan.then_some(register.1)
    }

    /// Registers that answer while the module clock is off.
    fn is_system(word: u32) -> bool {
        matches!(
            word,
            CLC | ID | ACCENCTR0 | OCS | KRSTCLR | KRST1 | KRST0 | ACCEN0
        )
    }

    fn node_of(word: u32) -> Option<(usize, u32)> {
        let offset = word.checked_sub(NODE_BASE).filter(|_| word < NODE_END)?;
        Some(((offset / NODE_SIZE) as usize, offset % NODE_SIZE))
    }

    fn check_enabled(&self, word: u32) -> Result<(), Fault> {
        if self.state.control.disabled && !Self::is_system(word) {
            return Err(Fault::Denied);
        }
        Ok(())
    }

    fn read_register(&self, word: u32, cycle: u64) -> Result<u32, Fault> {
        if let Some(name) = self.ttcan(word) {
            return Err(unsupported(&format!("MCMCAN TTCAN register {name}")));
        }
        if let Some((n, offset)) = Self::node_of(word) {
            if offset == 0x100 {
                return Err(unsupported(
                    "MCMCAN CREL: the value is not documented locally",
                ));
            }
            let node = self.state.nodes.get(n).ok_or(Fault::Denied)?;
            return node.peek(offset, cycle).ok_or(Fault::Denied);
        }
        if !self.has_register(word) {
            return Err(Fault::Denied);
        }
        let c = &self.state.control;
        Ok(match word {
            CLC => (u32::from(c.disabled) * 3) | (u32::from(c.sleep_ignored) << 3),
            ID => {
                return Err(unsupported(
                    "MCMCAN ID: the value is not documented locally",
                ));
            }
            MCR => c.mcr,
            BUFADR | MECR | MESTAT | KRSTCLR => 0,
            ACCENCTR0 => c.accenctr,
            OCS => c.ocs,
            KRST1 => c.krst1.into(),
            KRST0 => u32::from(c.krst0) | u32::from(c.reset_done) << 1,
            ACCEN0 => c.accen,
            _ => return Err(Fault::Denied),
        })
    }

    fn write_register(
        &mut self,
        word: u32,
        value: u32,
        lanes: u32,
        ctx: &mut Ctx,
    ) -> Result<(), Fault> {
        if let Some(name) = self.ttcan(word) {
            return Err(unsupported(&format!("MCMCAN TTCAN register {name}")));
        }
        if let Some((n, offset)) = Self::node_of(word) {
            return self.write_node(n, offset, value, lanes, ctx);
        }
        if !self.has_register(word) {
            return Err(Fault::Denied);
        }
        let open = ctx.requester();
        let c = &mut self.state.control;
        let set = value & lanes;
        match word {
            CLC | KRSTCLR | KRST1 | KRST0 if !open.endinit_open => return Err(Fault::Denied),
            ACCENCTR0 | ACCEN0 if !open.safety_open => return Err(Fault::Denied),
            CLC if lanes & 1 != 0 => {
                c.disabled = bit(value, 0);
                c.sleep_ignored = bit(value, 3);
                self.apply_clock(ctx.now());
            }
            CLC | ID | MESTAT => {}
            MCR => self.write_mcr(value, lanes)?,
            BUFADR | MECR if set != 0 => {
                return Err(unsupported("MCMCAN BUFADR and MECR"));
            }
            BUFADR | MECR => {}
            ACCENCTR0 => c.accenctr = merge(c.accenctr, value, lanes),
            ACCEN0 => c.accen = merge(c.accen, value, lanes),
            OCS if set & 7 != 0 => return Err(unsupported("MCMCAN trigger bus")),
            // SUS changes only together with its write protection bit.
            OCS if bit(set, 28) => c.ocs = merge(c.ocs, value, lanes & 0x0F00_0000),
            OCS => {}
            KRSTCLR if bit(set, 0) => c.reset_done = false,
            KRSTCLR => {}
            KRST0 | KRST1 if lanes & 1 != 0 => {
                *(if word == KRST0 {
                    &mut c.krst0
                } else {
                    &mut c.krst1
                }) = bit(value, 0);
                if c.krst0 && c.krst1 {
                    self.kernel_reset();
                }
            }
            KRST0 | KRST1 => {}
            _ => return Err(Fault::Denied),
        }
        Ok(())
    }

    /// Both reset request bits are set. The RAM, CLC and the access rights keep their values.
    fn kernel_reset(&mut self) {
        let s = &mut self.state;
        s.nodes = Default::default();
        s.control.mcr = 0;
        (s.control.krst0, s.control.krst1) = (false, false);
        s.control.reset_done = true;
    }

    fn write_mcr(&mut self, value: u32, lanes: u32) -> Result<(), Fault> {
        let s = &mut self.state;
        let new = merge(s.control.mcr, value, lanes);
        if new & 0x0F00_0000 != 0 {
            return Err(unsupported("MCMCAN MCR.NODE and DXCM"));
        }
        let change = new & CHANGE == CHANGE;
        let clocks = if change { new } else { s.control.mcr } & 0xFF;
        for (n, node) in s.nodes.iter().enumerate() {
            let select = bits(clocks, 2 * n as u32, 2);
            if select == 2 {
                return Err(unsupported(
                    "MCMCAN MCR.CLKSEL without the asynchronous clock",
                ));
            }
            if select == 0 && !node.is_initializing() {
                return Err(unsupported("MCMCAN clock removed from a running node"));
            }
        }
        if change && new & !s.control.mcr & RINIT != 0 {
            s.ram.clear();
        }
        s.control.mcr = new & (RINIT | CHANGE) | clocks;
        Ok(())
    }

    fn write_node(
        &mut self,
        n: usize,
        offset: u32,
        value: u32,
        lanes: u32,
        ctx: &mut Ctx,
    ) -> Result<(), Fault> {
        if bits(self.state.control.mcr, 2 * n as u32, 2) == 0 {
            return Err(unsupported(
                "MCMCAN node write before MCR.CLKSEL gives it a clock",
            ));
        }
        self.with_node(n, ctx, |node, env| node.write(offset, value, lanes, env))
            .unwrap_or(Err(Fault::Denied))
    }

    fn with_node<R>(
        &mut self,
        n: usize,
        ctx: &mut Ctx,
        act: impl FnOnce(&mut Node, &mut Env) -> R,
    ) -> Option<R> {
        let s = &mut self.state;
        let cycle = s.pacer.cycle(ctx.now());
        let mut env = Env {
            ram: &mut s.ram,
            ctx,
            cycle,
        };
        let node = s.nodes.get_mut(n)?;
        if let Some(touched) = self.touched.get_mut(n) {
            *touched = true;
        }
        let result = act(node, &mut env);
        node.settle(&mut env);
        Some(result)
    }

    fn apply_clock(&mut self, now: SimTime) {
        let rate = self.state.clock.filter(|_| !self.state.control.disabled);
        self.state.pacer.change(now, rate);
    }

    /// Level at the receive input of a node: the module-internal bus or the selected pin.
    fn received(&self, n: usize) -> bool {
        let s = &self.state;
        match s.nodes.get(n) {
            Some(node) if node.on_internal_bus() => s
                .nodes
                .iter()
                .filter(|node| node.on_internal_bus())
                .all(|node| node.engine.output()),
            Some(node) => s
                .inputs
                .get(n)
                .and_then(|i| i.get(node.rx_select()))
                .copied()
                .unwrap_or(true),
            None => true,
        }
    }

    /// The times when a node needs its events.
    fn due(node: &Node, pacer: &Pacer, now: SimTime) -> [Option<SimTime>; TIMERS] {
        [
            node.engine.next_timer(),
            node.timestamp_wrap(),
            node.timeout_expiry(),
        ]
        .map(|cycle| Some(pacer.time(cycle?)?.max(now)))
    }

    /// Purpose: Carry level changes to the nodes and the pins, and set the timers anew.
    /// Constraints: Nodes that are not in `touched` must have the pin and timers that they had.
    /// Requirements: None
    /// Plans: 34@plans/20270101_155719_faster-can.md
    fn update(&mut self, ctx: &mut Ctx) {
        for n in 0..NODES {
            let level = self.received(n);
            let now = self.state.nodes.get(n).map(|node| node.engine.level());
            if now != Some(level) {
                self.with_node(n, ctx, |node, env| node.input(level, env));
            }
        }
        let touched = std::mem::take(&mut self.touched);
        let s = &mut self.state;
        for (n, (node, pin)) in s.nodes.iter().zip(&mut s.outputs).enumerate() {
            let level = if touched[n] { node.pin_level() } else { *pin };
            debug_assert_eq!(level, node.pin_level(), "node {n} changed unseen");
            if level != *pin {
                *pin = level;
                ctx.output(Port(n as u16), Drive::strong(level));
            }
        }
        let now = ctx.now();
        s.now = now;
        for (n, (node, timers)) in s.nodes.iter().zip(&mut s.timers).enumerate() {
            let late = timers.iter().flatten().any(|&t| t < now);
            if !touched[n] && !late {
                debug_assert_eq!(*timers, Self::due(node, &s.pacer, now), "node {n}");
                continue;
            }
            let due = Self::due(node, &s.pacer, now);
            for (kind, (at, timer)) in due.into_iter().zip(timers).enumerate() {
                if at == *timer {
                    continue;
                }
                *timer = at;
                let token = Token((n * NODES + kind) as u32);
                match at {
                    Some(at) => ctx.schedule(at, token),
                    None => ctx.cancel(token),
                }
            }
        }
    }

    fn error(offset: u32, access: Access, width: Width, fault: Fault) -> BusError {
        BusError {
            addr: offset,
            access,
            width,
            kind: match fault {
                Fault::Denied => BusErrorKind::Denied,
                Fault::Unsupported(what) => BusErrorKind::Unsupported { what },
            },
        }
    }

    fn try_read(&mut self, offset: u32, width: Width, ctx: &Ctx) -> Result<u32, Fault> {
        let (word, shift, lanes) = split(offset, width).ok_or(Fault::Denied)?;
        self.check_enabled(word)?;
        if word < CLC {
            let ram = &self.state.ram;
            return ram.read(offset, width.bytes()).ok_or(Fault::Denied);
        }
        let cycle = self.state.pacer.cycle(ctx.now());
        // Software polls these. The registers without a model are not among them.
        let polled = Self::node_of(word).and_then(|(n, register)| {
            let node = self.state.nodes.get_mut(n)?;
            node.read(register, cycle).ok()
        });
        let value = match polled {
            Some(value) => value,
            None => self.read_register(word, cycle)?,
        };
        Ok((value & lanes) >> shift)
    }

    fn try_write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), Fault> {
        let (word, shift, lanes) = split(offset, width).ok_or(Fault::Denied)?;
        self.check_enabled(word)?;
        if word < CLC {
            let ram = &mut self.state.ram;
            return ram.write(offset, width.bytes(), data).ok_or(Fault::Denied);
        }
        self.write_register(word, data << shift, lanes, ctx)
    }
}

impl Peripheral for Mcmcan {
    /// "TXD00" is module 0, node 0. "RXD13B" is module 1, node 3, input B.
    fn port(&self, name: &str) -> Option<Port> {
        let digit = |c: Option<char>| c?.to_digit(10);
        let (kind, rest) = name.split_at_checked(3)?;
        let mut rest = rest.chars();
        let module = digit(rest.next())?;
        let node = digit(rest.next())? as usize;
        if module != u32::from(self.config.index) || node >= NODES {
            return None;
        }
        let port = match (kind, rest.next(), rest.next()) {
            ("TXD", None, None) => node,
            ("RXD", Some(letter @ 'A'..='H'), None) => {
                FIRST_RX_PORT + node * INPUTS + (letter as usize - 'A' as usize)
            }
            _ => return None,
        };
        Some(Port(port as u16))
    }

    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        (0..16)
            .find(|n| name.strip_prefix("INT") == Some(n.to_string().as_str()))
            .map(IrqLine)
    }

    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Can]
    }

    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        let s = &mut self.state;
        if kind == ResetKind::Module {
            self.kernel_reset();
        } else {
            s.control = Control::default();
            s.nodes = Default::default();
            if kind == ResetKind::PowerOn {
                s.ram.clear();
            }
            self.apply_clock(ctx.now());
        }
        self.touched = [true; NODES];
        // Report each pin once, so that the nets have a level from the start.
        self.state.outputs = [false; NODES];
        self.update(ctx);
    }

    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        self.try_read(offset, width, ctx)
            .map_err(|f| Self::error(offset, Access::Read, width, f))
    }

    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        let result = self.try_write(offset, width, data, ctx);
        if offset >= CLC {
            if Self::node_of(offset).is_none() {
                self.touched = [true; NODES];
            }
            self.update(ctx);
        }
        result.map_err(|f| Self::error(offset, Access::Write, width, f))
    }

    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        let (word, shift, lanes) = split(offset, width)?;
        self.check_enabled(word).ok()?;
        if word < CLC {
            return self.state.ram.read(offset, width.bytes());
        }
        let cycle = self.state.pacer.cycle(self.state.now);
        let value = self.read_register(word, cycle).ok()?;
        Some((value & lanes) >> shift)
    }

    fn steady(&self, offset: u32, _width: Width) -> bool {
        match Self::node_of(offset & !3) {
            Some((n, register)) => self
                .state
                .nodes
                .get(n)
                .is_some_and(|node| node.steady(register)),
            None => true,
        }
    }

    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        let (n, kind) = (token.0 as usize / NODES, token.0 as usize % NODES);
        if let Some(timer) = self.state.timers.get_mut(n).and_then(|t| t.get_mut(kind)) {
            *timer = None;
        }
        self.with_node(n, ctx, |node, env| node.advance(env));
        self.update(ctx);
    }

    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        if clock == Clock::Can {
            self.state.clock = rate;
            self.apply_clock(ctx.now());
            self.touched = [true; NODES];
            self.update(ctx);
        }
    }

    fn input(&mut self, port: Port, level: Logic, ctx: &mut Ctx) {
        let Some(index) = usize::from(port.0).checked_sub(FIRST_RX_PORT) else {
            return;
        };
        let pin = self.state.inputs.get_mut(index / INPUTS);
        if let Some(pin) = pin.and_then(|p| p.get_mut(index % INPUTS)) {
            // An open or undefined input reads as recessive.
            *pin = level.known().unwrap_or(true);
            self.update(ctx);
        }
    }

    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::{Modeled, Partial, Unsupported};
        [
            (
                "classic CAN and ISO CAN FD at bit level",
                Modeled,
                "Arbitration, stuffing, CRC, acknowledgement, error and overload frames. The CAN \
                 FD stuff count and CRC start values have no local source.",
            ),
            (
                "message handling",
                Modeled,
                "Filters, receive FIFOs and buffers, transmit buffers, FIFO, queue and events. \
                 Priorities and status details come from knowledge of Bosch M_CAN, whose manual \
                 is not available locally.",
            ),
            (
                "fault confinement",
                Modeled,
                "Error counters, error passive, bus-off and recovery after 129 times 11 \
                 recessive bits.",
            ),
            (
                "interrupt routing",
                Partial,
                "One service request for each newly set and enabled flag. The request logic has \
                 no local source.",
            ),
            (
                "message RAM",
                Partial,
                "Initialization takes no time. ECC and the access ranges of STARTADR and ENDADR \
                 have no effect.",
            ),
            (
                "access protection",
                Partial,
                "ENDINIT applies. ACCEN values are stored, not enforced.",
            ),
            ("TTCAN", Unsupported, "Access to its registers stops."),
            (
                "node timers, debug messages, DMA buffer BUFADR",
                Unsupported,
                "A write that enables them stops.",
            ),
            (
                "external timestamp, LOUT, TEST.TX sample point output",
                Unsupported,
                "A write that enables them stops.",
            ),
            (
                "debug suspend",
                Unsupported,
                "OCS.SUS is stored without effect.",
            ),
        ]
        .into_iter()
        .map(|(feature, status, note)| Capability {
            feature: feature.into(),
            status,
            note: note.into(),
        })
        .collect()
    }

    fn save(&self) -> Vec<u8> {
        state::save(&self.state)
    }

    fn load(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let size = self.config.ram_size;
        self.state = state::load(bytes, |s: &State| {
            s.ram.size() == size && s.nodes.iter().all(Node::is_valid)
        })?;
        self.touched = [true; NODES];
        Ok(())
    }
}
