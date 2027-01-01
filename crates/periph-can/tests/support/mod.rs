//! A test bench: the module with an event queue, a CAN bus on its pins, and a driver that writes
//! the registers in the order of iLLD.
#![allow(dead_code)] // Each test binary uses a part of it.

use periph_can::{CanWire, Mcmcan, McmcanConfig, Participant, Transceiver};
use sim_kernel::{Rate, SimTime};
use sim_nets::{Drive, Logic};
use sim_periph::{Clock, Ctx, Effect, Peripheral, Port, Requester, ResetKind, Token};
use std::collections::BTreeMap;
use tricore_memory::{BusError, Width};

pub const CAN_HZ: u64 = 80_000_000;
/// One bit at 500 kbit/s, in picoseconds.
pub const BIT: u64 = 2_000_000;

pub const MCR: u32 = 0x8030;
/// Offsets inside a node, from IfxCan_reg.h.
pub const GRINT1: u32 = 0x014;
pub const GRINT2: u32 = 0x018;
pub const NPCR: u32 = 0x040;
pub const DBTP: u32 = 0x10C;
pub const TEST: u32 = 0x110;
pub const CCCR: u32 = 0x118;
pub const NBTP: u32 = 0x11C;
pub const TSCC: u32 = 0x120;
pub const TSCV: u32 = 0x124;
pub const TOCC: u32 = 0x128;
pub const TOCV: u32 = 0x12C;
pub const ECR: u32 = 0x140;
pub const PSR: u32 = 0x144;
pub const TDCR: u32 = 0x148;
pub const IR: u32 = 0x150;
pub const IE: u32 = 0x154;
pub const GFC: u32 = 0x180;
pub const SIDFC: u32 = 0x184;
pub const XIDFC: u32 = 0x188;
pub const HPMS: u32 = 0x194;
pub const NDAT1: u32 = 0x198;
pub const RXF0C: u32 = 0x1A0;
pub const RXF0S: u32 = 0x1A4;
pub const RXF0A: u32 = 0x1A8;
pub const RXBC: u32 = 0x1AC;
pub const RXF1C: u32 = 0x1B0;
pub const RXF1S: u32 = 0x1B4;
pub const RXF1A: u32 = 0x1B8;
pub const RXESC: u32 = 0x1BC;
pub const TXBC: u32 = 0x1C0;
pub const TXFQS: u32 = 0x1C4;
pub const TXESC: u32 = 0x1C8;
pub const TXBRP: u32 = 0x1CC;
pub const TXBAR: u32 = 0x1D0;
pub const TXBCR: u32 = 0x1D4;
pub const TXBTO: u32 = 0x1D8;
pub const TXBCF: u32 = 0x1DC;
pub const TXBTIE: u32 = 0x1E0;
pub const TXBCIE: u32 = 0x1E4;
pub const TXEFC: u32 = 0x1F0;
pub const TXEFS: u32 = 0x1F4;
pub const TXEFA: u32 = 0x1F8;

/// Default RAM areas of IfxCan_Can_initNodeConfig, relative to the area of the node.
pub const STD_FILTERS: u32 = 0x0;
pub const EXT_FILTERS: u32 = 0x80;
pub const FIFO0: u32 = 0x100;
pub const FIFO1: u32 = 0x200;
pub const RX_BUFFERS: u32 = 0x300;
pub const TX_EVENTS: u32 = 0x400;
pub const TX_BUFFERS: u32 = 0x440;

pub struct Rig {
    pub can: Mcmcan,
    pub now: SimTime,
    pub queue: BTreeMap<Token, SimTime>,
    /// Service requests with their line.
    pub services: Vec<(SimTime, u16)>,
    pub unsupported: Vec<String>,
    /// Levels of the transmit pins, and their edges.
    pub txd: [bool; 4],
    pub edges: Vec<(SimTime, usize, bool)>,
    /// Calls of `Peripheral::event`.
    pub events: u64,
    pub bus: Option<CanWire>,
    /// Module nodes on the bus. Their place is the number of the transceiver. The participants
    /// follow them.
    pub wired: Vec<usize>,
    pub others: Vec<Participant>,
    pub requester: Requester,
}

fn logic(recessive: bool) -> Logic {
    if recessive { Logic::High } else { Logic::Low }
}

impl Rig {
    /// Clocked and out of reset, with nothing on the pins.
    pub fn bare(config: McmcanConfig) -> Self {
        let mut rig = Rig {
            can: Mcmcan::new(config),
            now: SimTime::from_ps(0),
            queue: BTreeMap::new(),
            services: Vec::new(),
            unsupported: Vec::new(),
            txd: [true; 4],
            edges: Vec::new(),
            events: 0,
            bus: None,
            wired: Vec::new(),
            others: Vec::new(),
            requester: Requester::OPEN,
        };
        rig.act(|can, ctx| {
            can.reset(ResetKind::PowerOn, ctx);
            can.clock_changed(Clock::Can, Rate::hz(CAN_HZ), ctx);
        });
        rig
    }

    /// Module 0 after `IfxCan_Can_initModule`.
    pub fn new() -> Self {
        let mut rig = Rig::bare(McmcanConfig::new(0, true));
        rig.init_module();
        rig
    }

    /// Connects module nodes and participants to one bus.
    pub fn connect(&mut self, nodes: &[usize], others: Vec<Participant>) {
        let transceivers = vec![Transceiver::default(); nodes.len() + others.len()];
        self.connect_with(nodes, others, &transceivers);
    }
    pub fn connect_with(
        &mut self,
        nodes: &[usize],
        others: Vec<Participant>,
        transceivers: &[Transceiver],
    ) {
        self.wired = nodes.to_vec();
        self.others = others;
        self.bus = Some(CanWire::new(transceivers));
        self.settle();
    }

    pub fn act<R>(&mut self, f: impl FnOnce(&mut Mcmcan, &mut Ctx) -> R) -> R {
        let mut ctx = Ctx::with_requester(self.now, self.requester);
        let result = f(&mut self.can, &mut ctx);
        for effect in ctx.into_effects() {
            match effect {
                Effect::Schedule { at, token } => {
                    assert!(at >= self.now, "event in the past");
                    self.queue.insert(token, at);
                }
                Effect::Cancel { token } => {
                    self.queue.remove(&token);
                }
                Effect::Output { port, drive } => {
                    let level = drive == Drive::strong(true);
                    let n = usize::from(port.0);
                    self.txd[n] = level;
                    self.edges.push((self.now, n, level));
                }
                Effect::Service { line } => self.services.push((self.now, line.0)),
                Effect::Unsupported { what } => self.unsupported.push(what),
                other => panic!("unexpected effect {other:?}"),
            }
        }
        result
    }

    /// Carries the outputs to the bus.
    fn settle(&mut self) {
        let Some(bus) = &mut self.bus else { return };
        for (place, &node) in self.wired.iter().enumerate() {
            bus.set_txd(self.now, place, self.txd[node]);
        }
        for (i, other) in self.others.iter().enumerate() {
            bus.set_txd(self.now, self.wired.len() + i, other.output());
        }
    }

    pub fn pin(&mut self, name: &str, level: Logic) {
        let port = self.can.port(name).expect("port name");
        self.act(|can, ctx| can.input(port, level, ctx));
        self.settle();
    }

    fn next(&self) -> Option<SimTime> {
        let bus = self.bus.as_ref().and_then(CanWire::next_event);
        let others = self.others.iter().filter_map(Participant::next_event);
        self.queue.values().copied().chain(bus).chain(others).min()
    }

    fn step(&mut self) {
        let due = self.queue.iter().find(|(_, at)| **at <= self.now);
        if let Some(token) = due.map(|(token, _)| *token) {
            self.queue.remove(&token);
            self.events += 1;
            self.act(|can, ctx| can.event(token, ctx));
        } else if let Some(i) = self
            .others
            .iter()
            .position(|o| o.next_event().is_some_and(|t| t <= self.now))
        {
            self.others[i].advance(self.now);
        } else if let Some(bus) = &mut self.bus {
            for (place, level) in bus.advance(self.now) {
                match self.wired.get(place) {
                    Some(&node) => {
                        let port = Port((16 + 8 * node) as u16);
                        self.act(|can, ctx| can.input(port, logic(level), ctx));
                    }
                    None => self.others[place - self.wired.len()].input(self.now, level),
                }
            }
        }
        self.settle();
    }

    pub fn run(&mut self, picoseconds: u64) {
        let end = self.now.after(picoseconds).expect("time");
        while let Some(at) = self.next().filter(|&at| at <= end) {
            self.now = self.now.max(at);
            self.step();
        }
        self.now = end;
    }
    pub fn run_bits(&mut self, bits: u64) {
        self.run(bits * BIT);
    }
    /// Runs until the condition holds, as a polling loop does.
    pub fn wait(&mut self, bits: u64, mut done: impl FnMut(&mut Self) -> bool) {
        for _ in 0..bits {
            if done(self) {
                return;
            }
            self.run_bits(1);
        }
        panic!("condition not reached");
    }

    pub fn try_write(&mut self, offset: u32, value: u32) -> Result<(), BusError> {
        let result = self.act(|can, ctx| can.write(offset, Width::Word, value, ctx));
        self.settle();
        result
    }
    pub fn try_read(&mut self, offset: u32) -> Result<u32, BusError> {
        self.act(|can, ctx| can.read(offset, Width::Word, ctx))
    }
    #[track_caller]
    pub fn write(&mut self, offset: u32, value: u32) {
        self.try_write(offset, value).expect("write");
    }
    #[track_caller]
    pub fn read(&mut self, offset: u32) -> u32 {
        self.try_read(offset).expect("read")
    }
    #[track_caller]
    pub fn set(&mut self, node: usize, register: u32, value: u32) {
        self.write(at(node, register), value);
    }
    #[track_caller]
    pub fn get(&mut self, node: usize, register: u32) -> u32 {
        self.read(at(node, register))
    }
    /// Read-modify-write, as a bit field access in C.
    pub fn modify(&mut self, node: usize, register: u32, clear: u32, set: u32) {
        let old = self.get(node, register);
        self.set(node, register, old & !clear | set);
    }

    /// `IfxCan_Can_initModule` and `IfxCan_Node_initClock` for all nodes.
    pub fn init_module(&mut self) {
        self.write(0x8000, 0);
        assert_eq!(self.read(0x8000) & 2, 0, "module enabled");
        for node in 0..4 {
            self.change_mcr(0xC000_0000, 0);
            self.change_mcr(0, 3 << (2 * node));
            let mcr = self.read(MCR);
            self.write(MCR, mcr & 0x3FFF_FFFF);
        }
        assert_eq!(self.read(MCR) & 0xFF, 0xFF);
    }
    fn change_mcr(&mut self, first: u32, second: u32) {
        let mcr = self.read(MCR);
        self.write(MCR, mcr | first | second);
    }

    /// `IfxCan_Node_enableConfigurationChange`.
    pub fn open(&mut self, node: usize) {
        if self.get(node, CCCR) & 1 != 0 {
            self.modify(node, CCCR, 2, 0);
            self.modify(node, CCCR, 1, 0);
        }
        self.modify(node, CCCR, 0, 1);
        assert_eq!(self.get(node, CCCR) & 1, 1);
        self.modify(node, CCCR, 0, 3);
    }
    /// `IfxCan_Node_disableConfigurationChange`.
    pub fn close(&mut self, node: usize) {
        self.modify(node, CCCR, 2, 0);
        self.modify(node, CCCR, 1, 0);
        assert_eq!(self.get(node, CCCR) & 3, 0);
    }

    /// Node initialization with the defaults of `IfxCan_Can_initNodeConfig`: 500 kbit/s and
    /// 1 Mbit/s with the sample point at 80 %, everything unfiltered to FIFO 0.
    pub fn init_node(&mut self, node: usize, fd: bool) {
        let base = ram(node);
        self.open(node);
        // 20 quanta of 8 cycles, and 20 quanta of 4 cycles.
        self.set(node, NBTP, 3 << 25 | 7 << 16 | 14 << 8 | 3);
        self.set(node, DBTP, 3 << 16 | 14 << 8 | 3 << 4 | 3);
        if fd {
            self.modify(node, CCCR, 0, 0x300);
        }
        self.close(node);

        self.open(node);
        self.set(node, SIDFC, (2 << 16) | (base + STD_FILTERS));
        self.set(node, XIDFC, (2 << 16) | (base + EXT_FILTERS));
        self.set(node, GFC, 0);
        self.set(node, RXF0C, (4 << 16) | (base + FIFO0));
        self.set(node, RXF1C, (4 << 16) | (base + FIFO1));
        self.set(node, RXBC, base + RX_BUFFERS);
        self.set(node, TXBC, (2 << 16) | (base + TX_BUFFERS));
        self.set(node, TXEFC, (4 << 16) | (base + TX_EVENTS));
        self.set(node, TXBTIE, 3);
        self.close(node);
    }

    /// Changes registers that need INIT and CCE.
    pub fn configure(&mut self, node: usize, values: &[(u32, u32)]) {
        self.open(node);
        for &(register, value) in values {
            self.set(node, register, value);
        }
        self.close(node);
    }

    /// `busLoopbackEnabled`.
    pub fn loop_back(&mut self, node: usize) {
        self.open(node);
        self.modify(node, NPCR, 0, 1 << 8);
        self.close(node);
    }

    /// Address of a transmit buffer of 8 data bytes.
    pub fn tx_buffer(node: usize, buffer: u32) -> u32 {
        ram(node) + TX_BUFFERS + 16 * buffer
    }

    /// Writes a classic standard frame to a buffer.
    pub fn fill(&mut self, node: usize, buffer: u32, id: u32, data: [u32; 2]) {
        let at = Self::tx_buffer(node, buffer);
        for (i, word) in [id << 18, 8 << 16, data[0], data[1]]
            .into_iter()
            .enumerate()
        {
            self.write(at + 4 * i as u32, word);
        }
    }
    /// `IfxCan_Can_sendMessage` with a dedicated buffer.
    pub fn send(&mut self, node: usize, buffer: u32, id: u32, data: [u32; 2]) {
        assert_eq!(self.get(node, TXBRP) >> buffer & 1, 0, "buffer busy");
        self.fill(node, buffer, id, data);
        self.modify(node, TXBAR, 0, 1 << buffer);
    }

    /// Identifier of the oldest standard frame in FIFO 0, which is then acknowledged.
    pub fn take_fifo0(&mut self, node: usize) -> Option<u32> {
        let status = self.get(node, RXF0S);
        if status & 0x7F == 0 {
            return None;
        }
        let index = status >> 8 & 0x3F;
        let r0 = self.read(ram(node) + FIFO0 + 16 * index);
        self.set(node, RXF0A, index);
        Some(r0 >> 18 & 0x7FF)
    }

    pub fn lines(&mut self) -> Vec<u16> {
        self.services.drain(..).map(|s| s.1).collect()
    }
}

pub fn at(node: usize, register: u32) -> u32 {
    0x8100 + 0x400 * node as u32 + register
}
/// Each node gets a quarter of the RAM of module 0.
pub fn ram(node: usize) -> u32 {
    0x2000 * node as u32
}
