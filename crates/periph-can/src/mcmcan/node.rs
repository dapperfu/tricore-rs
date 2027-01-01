//! One M_CAN node: registers, interrupts and the link to the protocol engine.

use super::counters::{Timeout, Timestamp};
use super::fifo::Ring;
use super::layout::*;
use super::ram::{MessageRam, OutOfRam};
use super::tx::Requests;
use crate::confine::CanError;
use crate::decode::FdFormat;
use crate::engine::{
    Activity, BitEngine, Compensation, EngineConfig, EngineEvent, EngineMode, FdLink, Segments,
};
use crate::frame::CanFormat;
use serde::{Deserialize, Serialize};
use sim_periph::{Ctx, IrqLine};

/// Surroundings of a node during a call.
pub struct Env<'a> {
    pub ram: &'a mut MessageRam,
    pub ctx: &'a mut Ctx,
    /// Current cycle of the CAN clock.
    pub cycle: u64,
}

/// Why a register access has no normal result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Denied,
    Unsupported(String),
}

/// No event since the last read of PSR.
const NO_CHANGE: u32 = 7;
/// CCCR bits.
const INIT: u32 = 1 << 0;
const CCE: u32 = 1 << 1;
const ASM: u32 = 1 << 2;
const CSA: u32 = 1 << 3;
const CSR: u32 = 1 << 4;
const MON: u32 = 1 << 5;
const TEST_ENABLE: u32 = 1 << 7;
/// Bits that need INIT and CCE: DAR, FDOE, BRSE, PXHD, EFBI, TXP and NISO.
const CONFIG_BITS: u32 = 0xF340;
/// Bits that need INIT and CCE to be set, but not to be cleared.
const SET_IN_CONFIG: u32 = ASM | MON | TEST_ENABLE;

/// Purpose: State of one node. Plain registers live in `file`, status with side effects in fields.
/// Requirements: None
/// Plans: 77@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD Infra/Sfr/TC37x/IfxCan_regdef.h, iLLD Can/Std/IfxCan.c, Can/Can/IfxCan_Can.c
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node {
    file: Vec<u32>,
    pub engine: BitEngine,
    pub(super) rx: [Ring; 2],
    pub(super) tx_events: Ring,
    pub(super) tx: Requests,
    pub(super) ndat: u64,
    pub(super) hpms: u32,
    flags: u32,
    /// PSR: last error codes, and the flags of the last CAN FD frame (RESI to PXE).
    lec: u32,
    dlec: u32,
    fd_flags: u32,
    /// Errors since the last read of ECR.
    logged: u32,
    /// Bus-off recovery sequences that PSR.LEC has reported.
    recovered: u32,
    /// EP, EW and BO at the last check.
    confinement: u32,
    timestamp: Timestamp,
    timeout: Timeout,
    /// Timestamp of the SOF of the current frame.
    pub(super) stamp: u16,
    /// A read of PSR or ECR changed the register.
    read_changed: bool,
}

impl Default for Node {
    fn default() -> Self {
        let mut file = vec![0; (NODE_SIZE / 4) as usize];
        for r in REGISTERS {
            if let Some(slot) = file.get_mut((r.offset / 4) as usize) {
                *slot = r.reset;
            }
        }
        Node {
            file,
            engine: BitEngine::default(),
            rx: Default::default(),
            tx_events: Ring::default(),
            tx: Requests::default(),
            ndat: 0,
            hpms: 0,
            flags: 0,
            lec: NO_CHANGE,
            dlec: NO_CHANGE,
            fd_flags: 0,
            logged: 0,
            recovered: 0,
            confinement: 0,
            timestamp: Timestamp::default(),
            timeout: Timeout::default(),
            stamp: 0,
            read_changed: false,
        }
    }
}

impl Node {
    pub fn is_valid(&self) -> bool {
        self.file.len() == (NODE_SIZE / 4) as usize
    }
    pub(super) fn get(&self, offset: u32) -> u32 {
        self.file.get((offset / 4) as usize).copied().unwrap_or(0)
    }
    fn set(&mut self, offset: u32, value: u32) {
        if let Some(slot) = self.file.get_mut((offset / 4) as usize) {
            *slot = value;
        }
    }

    pub fn is_initializing(&self) -> bool {
        self.get(CCCR) & INIT != 0
    }
    fn is_configuring(&self) -> bool {
        self.get(CCCR) & (INIT | CCE) == INIT | CCE
    }
    /// Connected to the bus inside the module instead of the pins.
    pub fn on_internal_bus(&self) -> bool {
        bit(self.get(NPCR), 8)
    }
    /// Selected receive input, 0 for A.
    pub fn rx_select(&self) -> usize {
        bits(self.get(NPCR), 0, 3) as usize
    }
    /// Level of the transmit pin. `true` is recessive.
    pub fn pin_level(&self) -> bool {
        match bits(self.get(TEST), 5, 2) {
            2 => false,
            3 => true,
            _ => self.on_internal_bus() || self.engine.output(),
        }
    }

    /// Value of a register at `cycle`, without side effects.
    pub fn peek(&self, offset: u32, cycle: u64) -> Option<u32> {
        let r = find(offset)?;
        Some(match offset {
            ISREG => self.signalled(),
            TEST => self.get(TEST) | u32::from(self.engine.level()) << 7,
            TSCV => self.timestamp.value(cycle).into(),
            TOCV => self.timeout.value(cycle),
            ECR => self.ecr(cycle),
            PSR => self.psr(cycle),
            IR => self.flags,
            HPMS => self.hpms,
            NDAT1 => self.ndat as u32,
            NDAT2 => (self.ndat >> 32) as u32,
            RXF0S => self.rx[0].status(self.rx_ring(0).size),
            RXF1S => self.rx[1].status(self.rx_ring(1).size),
            TXFQS => self.tx_fifo_status(),
            TXBRP => self.tx.pending,
            TXBCR => self.tx.cancel,
            TXBTO => self.tx.occurred,
            TXBCF => self.tx.cancelled,
            TXEFS => self.tx_events.status(self.event_ring().size),
            _ => self.file.get((r.offset / 4) as usize).copied()?,
        })
    }

    pub fn read(&mut self, offset: u32, cycle: u64) -> Result<u32, Fault> {
        let value = self.peek(offset, cycle).ok_or(Fault::Denied)?;
        match offset {
            PSR => {
                self.read_changed = value & 0x7F07 != 0x707;
                self.recovered = self.engine.recovery_count(cycle).unwrap_or(0);
                (self.lec, self.dlec, self.fd_flags) = (NO_CHANGE, NO_CHANGE, 0);
            }
            ECR => {
                self.read_changed = self.logged != 0;
                self.logged = 0;
            }
            _ => {}
        }
        Ok(value)
    }

    /// Whether a repeated read gives the same value until the next event.
    pub fn steady(&self, offset: u32) -> bool {
        let recovering = self.engine.errors.bus_off && !self.engine.is_stopped();
        match offset {
            TSCV | TOCV => false,
            PSR | ECR => !self.read_changed && !recovering,
            _ => true,
        }
    }

    fn ecr(&self, cycle: u64) -> u32 {
        let errors = self.engine.errors;
        // During recovery the receive counter shows the sequences of 11 recessive bits.
        let rec = match self.engine.recovery_count(cycle) {
            Some(n) => n & 0x7F,
            None => u32::from(errors.rec.min(127)),
        };
        u32::from(errors.tec.min(255))
            | rec << 8
            | u32::from(errors.rec >= 128) << 15
            | self.logged << 16
    }

    fn psr(&self, cycle: u64) -> u32 {
        // Each recovery sequence of 11 recessive bits reports a Bit0 error.
        let recovery = self.engine.recovery_count(cycle).unwrap_or(0);
        let lec = if recovery > self.recovered {
            5
        } else {
            self.lec
        };
        let activity = match self.engine.activity() {
            Activity::Synchronizing => 0,
            Activity::Idle => 1,
            Activity::Receiver => 2,
            Activity::Transmitter => 3,
        };
        lec | activity << 3
            | self.confinement_bits()
            | self.dlec << 8
            | self.fd_flags
            | self.engine.secondary_sample_point() << 16
    }

    /// EP, EW and BO at their places in PSR.
    fn confinement_bits(&self) -> u32 {
        let e = self.engine.errors;
        u32::from(e.passive()) << 5 | u32::from(e.warning()) << 6 | u32::from(e.bus_off) << 7
    }

    /// Writes the bits of a register that `lanes` selects.
    pub fn write(
        &mut self,
        offset: u32,
        value: u32,
        lanes: u32,
        env: &mut Env,
    ) -> Result<(), Fault> {
        let r = find(offset).ok_or(Fault::Denied)?;
        match r.rule {
            Rule::Status => return Ok(()),
            Rule::Config if !self.is_configuring() => return Ok(()),
            Rule::Safety if !env.ctx.requester().safety_open => return Err(Fault::Denied),
            Rule::Unmodeled if value & r.mask != 0 => {
                return Err(Fault::Unsupported(format!("MCMCAN register {}", r.name)));
            }
            Rule::Unmodeled => return Ok(()),
            _ => {}
        }
        let old = self.get(offset);
        let new = merge(old, value, lanes & r.mask);
        let command = value & lanes;
        match offset {
            CCCR => return self.write_cccr(new, env),
            TEST if self.get(CCCR) & TEST_ENABLE == 0 => return Ok(()),
            TEST if bits(new, 5, 2) == 1 => {
                return Err(Fault::Unsupported("MCMCAN TEST.TX sample point".into()));
            }
            NPCR if bit(new, 9) => {
                return Err(Fault::Unsupported("MCMCAN NPCR.LOUT".into()));
            }
            TSCC if new & 2 != 0 => {
                return Err(Fault::Unsupported("MCMCAN external timestamp".into()));
            }
            TSCV if lanes != 0 => self.timestamp.clear(env.cycle),
            TOCV => self.restart_timeout(env.cycle),
            IR => {
                self.flags &= !command;
                // The status bits follow their interrupt flags.
                for (n, ring) in self.rx.iter_mut().enumerate() {
                    if command & ir::RF0L << (4 * n) != 0 {
                        ring.clear_lost();
                    }
                }
                if command & ir::TEFL != 0 {
                    self.tx_events.clear_lost();
                }
            }
            IE => {
                self.set(IE, new);
                self.signal(self.flags & new & !old, env.ctx);
            }
            NDAT1 => self.ndat &= !u64::from(command),
            NDAT2 => self.ndat &= !(u64::from(command) << 32),
            RXF0A | RXF1A if lanes & r.mask != 0 => {
                let n = usize::from(offset == RXF1A);
                let size = self.rx_ring(n).size;
                self.rx[n].acknowledge(new, size);
                self.fifo_read(2 + n as u32, self.rx[n].is_empty());
            }
            TXEFA if lanes & r.mask != 0 => {
                let size = self.event_ring().size;
                self.tx_events.acknowledge(new, size);
                self.fifo_read(1, self.tx_events.is_empty());
            }
            TXBAR if !self.is_configuring() && self.may_send() => {
                self.add_requests(command, env.ctx);
            }
            TXBCR => self.cancel_requests(command, env.ctx),
            _ => {}
        }
        self.set(offset, new);
        Ok(())
    }

    /// Requests are held in reset in bus monitoring mode.
    fn may_send(&self) -> bool {
        self.get(CCCR) & MON == 0 || self.mode().loopback
    }

    fn write_cccr(&mut self, new: u32, env: &mut Env) -> Result<(), Fault> {
        let old = self.get(CCCR);
        let open = self.is_configuring();
        let mut now = old & (CONFIG_BITS | CSA) | new & (INIT | CSR);
        if open {
            now = now & !CONFIG_BITS | new & CONFIG_BITS;
        }
        now |= new & SET_IN_CONFIG & if open { SET_IN_CONFIG } else { old };
        // CCE needs INIT from an earlier write, and falls with INIT.
        if new & old & INIT != 0 {
            now |= new & CCE;
        }
        if now & CSR == 0 {
            now &= !CSA;
        }
        self.set(CCCR, now);
        if now & TEST_ENABLE == 0 {
            self.set(TEST, 0);
        }
        if now & CCE & !old != 0 {
            self.clear_status();
        }
        match (old & INIT != 0, now & INIT != 0) {
            (true, false) => self.start(env.cycle),
            (false, true) => self.halt(env)?,
            (false, false) => self.engine.set_mode(self.mode()),
            (true, true) => {}
        }
        Ok(())
    }

    /// Setting CCE resets the status of buffers and FIFOs.
    fn clear_status(&mut self) {
        self.hpms = 0;
        self.rx = Default::default();
        self.tx = Requests::default();
        self.tx_events = Ring::default();
    }

    fn mode(&self) -> EngineMode {
        let cccr = self.get(CCCR);
        EngineMode {
            silent: cccr & MON != 0,
            loopback: bit(self.get(TEST), 4),
            restricted: cccr & ASM != 0,
            pause: bit(cccr, 14),
        }
    }

    fn engine_config(&self) -> EngineConfig {
        let (n, d, cccr) = (self.get(NBTP), self.get(DBTP), self.get(CCCR));
        let tdcr = self.get(TDCR);
        EngineConfig {
            nominal: Segments {
                quantum: bits(n, 16, 9) + 1,
                segment1: bits(n, 8, 8) + 1,
                segment2: bits(n, 0, 7) + 1,
                jump_width: bits(n, 25, 7) + 1,
            },
            fd: bit(cccr, 8).then(|| FdLink {
                format: FdFormat {
                    iso: !bit(cccr, 15),
                    exception: !bit(cccr, 12),
                },
                data: Segments {
                    quantum: bits(d, 16, 5) + 1,
                    segment1: bits(d, 8, 5) + 1,
                    segment2: bits(d, 4, 4) + 1,
                    jump_width: bits(d, 0, 4) + 1,
                },
                compensation: bit(d, 23).then(|| Compensation {
                    offset: bits(tdcr, 8, 7),
                    window: bits(tdcr, 0, 7),
                }),
            }),
            mode: self.mode(),
        }
    }

    /// INIT was cleared.
    fn start(&mut self, cycle: u64) {
        let config = self.engine_config();
        self.recovered = 0;
        self.engine.start(cycle, config);
        if self.get(TSCC) & 3 == 1 {
            self.timestamp.start(cycle, self.count_period());
        }
        if self.timeout_source() == Some(0) {
            self.restart_timeout(cycle);
        }
    }

    /// INIT was set, by software or by bus-off.
    fn halt(&mut self, env: &mut Env) -> Result<(), Fault> {
        self.engine.stop();
        self.timestamp.stop(env.cycle);
        self.timeout.stop(env.cycle);
        self.attempt_ended(false, env).map_err(Fault::from)
    }

    /// Cycles of one count of the timestamp and timeout counters.
    fn count_period(&self) -> u64 {
        let prescaler = u64::from(bits(self.get(TSCC), 16, 4)) + 1;
        self.engine_config().nominal.bit() * prescaler
    }

    /// TOCC.TOS while the timeout counter is enabled: 0 continuous, 1 event FIFO, 2 and 3 the
    /// receive FIFOs.
    fn timeout_source(&self) -> Option<u32> {
        let tocc = self.get(TOCC);
        bit(tocc, 0).then(|| bits(tocc, 1, 2))
    }

    /// In continuous mode a write of TOCV presets the counter. Otherwise the FIFO controls it.
    fn restart_timeout(&mut self, cycle: u64) {
        if self.timeout_source() != Some(0) {
            return;
        }
        self.timeout.preset(self.get(TOCC) >> 16);
        if !self.is_initializing() {
            self.timeout.start(cycle, self.count_period());
        }
    }

    /// The first element entered the FIFO that `source` names.
    pub(super) fn fifo_filled(&mut self, source: u32, cycle: u64) {
        if self.timeout_source() == Some(source) {
            self.timeout.preset(self.get(TOCC) >> 16);
            self.timeout.start(cycle, self.count_period());
        }
    }
    fn fifo_read(&mut self, source: u32, empty: bool) {
        if empty && self.timeout_source() == Some(source) {
            self.timeout.preset(self.get(TOCC) >> 16);
        }
    }

    pub fn timestamp_wrap(&self) -> Option<u64> {
        self.timestamp.next_wrap()
    }
    pub fn timeout_expiry(&self) -> Option<u64> {
        self.timeout.expiry()
    }

    /// Handles everything that is due at the current cycle. The caller settles the node.
    pub fn advance(&mut self, env: &mut Env) {
        if let Some(at) = self.timestamp_wrap().filter(|&at| at <= env.cycle) {
            self.timestamp.wrapped(at);
            self.raise(ir::TSW, env.ctx);
        }
        if self.timeout.is_running() && self.timeout_expiry().is_some_and(|at| at <= env.cycle) {
            self.timeout.stop(env.cycle);
            self.restart_timeout(env.cycle);
            self.raise(ir::TOO, env.ctx);
        }
        self.engine.timer(env.cycle);
    }

    pub fn input(&mut self, level: bool, env: &mut Env) {
        self.engine.input(env.cycle, level);
    }

    /// Runs after each call that may change the engine: takes over what it reports, and offers it the next frame.
    pub fn settle(&mut self, env: &mut Env) {
        for event in self.engine.take_events() {
            if self.handle(event, env).is_err() {
                env.ctx
                    .unsupported("MCMCAN message RAM element outside the RAM");
            }
        }
        self.check_confinement(env.ctx);
        if self.tx.sending.is_some() || self.is_initializing() {
            return;
        }
        match self.candidate(env) {
            Ok(next) => {
                self.tx.offered = next.filter(|_| self.may_send());
                let frame = self.tx.offered.map(|(_, e)| e.frame);
                self.engine.offer(env.cycle, frame);
            }
            Err(OutOfRam) => env
                .ctx
                .unsupported("MCMCAN transmit buffer outside the message RAM"),
        }
        let stopping = self.get(CCCR) & CSR != 0 && self.engine.is_idle();
        if stopping && self.tx.pending == 0 {
            // Clock stop: the node acknowledges once it has nothing left to do.
            self.engine.stop();
            self.timestamp.stop(env.cycle);
            self.timeout.stop(env.cycle);
            self.set(CCCR, self.get(CCCR) | INIT | CSA);
        }
    }

    fn handle(&mut self, event: EngineEvent, env: &mut Env) -> Result<(), OutOfRam> {
        match event {
            EngineEvent::Started { transmitter } => {
                self.stamp = self.timestamp.value(env.cycle);
                self.tx.sending = self.tx.offered.filter(|_| transmitter);
            }
            EngineEvent::ArbitrationLost => self.attempt_ended(false, env)?,
            EngineEvent::Transmitted => {
                let fast = self.tx.sending.is_some_and(|(_, e)| {
                    matches!(e.frame.format, CanFormat::Fd { brs: true, .. })
                });
                self.succeeded(fast);
                self.attempt_ended(true, env)?;
            }
            EngineEvent::Received(frame) => {
                let mut fast = false;
                if let CanFormat::Fd { brs, esi, .. } = frame.format {
                    fast = brs;
                    self.fd_flags |= 1 << 13 | u32::from(brs) << 12 | u32::from(esi) << 11;
                }
                self.succeeded(fast);
                self.receive(&frame, env)?;
            }
            EngineEvent::Error {
                error,
                transmitter,
                fast,
            } => {
                let code = match error {
                    CanError::Stuff => 1,
                    CanError::Form => 2,
                    CanError::Ack => 3,
                    CanError::Bit1 => 4,
                    CanError::Bit0 => 5,
                    CanError::Crc => 6,
                };
                if fast {
                    self.dlec = code;
                    self.raise(ir::PED, env.ctx);
                } else {
                    self.lec = code;
                    self.raise(ir::PEA, env.ctx);
                }
                if transmitter {
                    self.attempt_ended(false, env)?;
                }
            }
            EngineEvent::Counted => {
                if self.logged == 0xFF {
                    self.raise(ir::ELO, env.ctx);
                } else {
                    self.logged += 1;
                }
            }
            EngineEvent::Exception => self.fd_flags |= 1 << 14,
            EngineEvent::BusOff => {
                // The node stops until software clears INIT.
                self.set(CCCR, self.get(CCCR) | INIT);
                self.engine.stop();
                self.timestamp.stop(env.cycle);
                self.timeout.stop(env.cycle);
            }
            EngineEvent::Recovered | EngineEvent::Synchronized | EngineEvent::Idle => {}
        }
        Ok(())
    }

    /// A frame ended without error. After a bit rate switch the data phase code reports it.
    fn succeeded(&mut self, fast: bool) {
        *(if fast { &mut self.dlec } else { &mut self.lec }) = 0;
    }

    fn check_confinement(&mut self, ctx: &mut Ctx) {
        let now = self.confinement_bits();
        let changed = now ^ self.confinement;
        if changed == 0 {
            return;
        }
        self.confinement = now;
        let mut flags = 0;
        for (bit, flag) in [(1 << 5, ir::EP), (1 << 6, ir::EW), (1 << 7, ir::BO)] {
            if changed & bit != 0 {
                flags |= flag;
            }
        }
        self.raise(flags, ctx);
    }

    /// Sets interrupt flags.
    pub(super) fn raise(&mut self, flags: u32, ctx: &mut Ctx) {
        let new = flags & ir::ALL & !self.flags;
        self.flags |= new;
        self.signal(new & self.get(IE), ctx);
    }

    /// Purpose: Send one service request for each interrupt group with a newly active flag.
    /// Assumptions: The family manual, which describes the request logic, is not available
    /// locally. A flag that is set already sends no further request.
    fn signal(&self, active: u32, ctx: &mut Ctx) {
        if active == 0 {
            return;
        }
        for (flags, _, register, field) in ir::GROUPS {
            if active & flags != 0 {
                let line = bits(self.get(register), field, 4) as u16;
                ctx.service(IrqLine(line));
            }
        }
    }

    /// ISREG: groups with an enabled and pending flag.
    fn signalled(&self) -> u32 {
        let active = self.flags & self.get(IE);
        ir::GROUPS
            .iter()
            .filter(|g| active & g.0 != 0)
            .fold(0, |v, g| v | 1 << g.1)
    }
}

impl From<OutOfRam> for Fault {
    fn from(_: OutOfRam) -> Self {
        Fault::Unsupported("MCMCAN message RAM element outside the RAM".into())
    }
}
