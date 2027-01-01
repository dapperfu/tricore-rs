//! I2C: a master with a FIFO and packets, on real pins.

mod bus;
mod packet;
mod regs;

use crate::bpi::{Bpi, Outcome};
use crate::regs::{Fault, field, merge, unsupported, word_registers};
use crate::timeline::Timeline;
use crate::wave::Pins;
use bus::{Bus, Symbol};
use packet::Packet;
use regs::*;
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use sim_nets::Logic;
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, IrqLine, Peripheral, Port, ResetKind, Token,
};
use std::collections::VecDeque;
use tricore_memory::Width;

pub const PORT_SCL: Port = Port(0);
pub const PORT_SDA: Port = Port(1);
/// SCLA. The inputs up to SCLH follow.
pub const PORT_SCLA: Port = Port(32);
pub const PORT_SDAA: Port = Port(40);

pub const IRQ_DTR: IrqLine = IrqLine(0);
pub const IRQ_ERR: IrqLine = IrqLine(1);
pub const IRQ_P: IrqLine = IrqLine(2);

const T_BUS: Token = Token(0);

/// Words of the FIFO.
const DEPTH: usize = 8;

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Registers {
    clc1: u32,
    run: bool,
    fdiv: u32,
    fdiv_high: u32,
    addrcfg: u32,
    fifocfg: u32,
    mrps: u32,
    tps: u32,
    /// Bytes of the last received packet.
    rps: u32,
    timcfg: u32,
    error_mask: u32,
    errors: u32,
    protocol_mask: u32,
    protocol: u32,
    /// The four data transfer requests of RIS.
    requests: u32,
    imsc: u32,
    pisel: u32,
}

impl Default for Registers {
    fn default() -> Self {
        Registers {
            clc1: DISR | DISS,
            run: false,
            fdiv: 0,
            fdiv_high: 0,
            addrcfg: 0,
            fifocfg: 0,
            mrps: 0,
            tps: 0,
            rps: 0,
            timcfg: 0,
            error_mask: 0,
            errors: 0,
            protocol_mask: 0,
            protocol: 0,
            requests: 0,
            imsc: 0,
            pisel: 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct State {
    bpi: Bpi,
    r: Registers,
    tx_fifo: VecDeque<u32>,
    rx_fifo: VecDeque<u32>,
    /// fI2C without CLC and CLC1.
    rate: Option<Rate>,
    time: Timeline,
    pins: Pins,
    /// Levels of the inputs from SCLA to SDAH.
    inputs: u32,
    bus: Bus,
    packet: Option<Packet>,
    /// The last packet ended early, and the driver may not know it yet.
    aborted: bool,
}

/// Purpose: Model I2C so that the iLLD master driver reaches devices over configured pads.
/// Rationale: Each step of the two lines is an event, because a device answers in every bit.
/// Assumptions: The family manual is not available locally. What the iLLD does not show is the
/// author's knowledge, and `capabilities` names it.
/// Requirements: None
/// Plans: 36@plans/20270101_151936_i2c-eeprom.md
/// Reference: iLLD TC3xx, IfxI2c_regdef.h, IfxI2c.c and IfxI2c_I2c.c
#[derive(Clone, Debug)]
pub struct I2c {
    st: State,
}

impl Default for I2c {
    fn default() -> Self {
        Self::new()
    }
}

impl I2c {
    pub fn new() -> Self {
        I2c {
            st: State {
                bpi: Bpi::default(),
                r: Registers::default(),
                tx_fifo: VecDeque::new(),
                rx_fifo: VecDeque::new(),
                rate: None,
                time: Timeline::new(SimTime::ZERO, None),
                pins: Pins::default(),
                inputs: u32::MAX,
                bus: Bus::default(),
                packet: None,
                aborted: false,
            },
        }
    }

    fn raise_protocol(&mut self, flags: u32, ctx: &mut Ctx) {
        self.st.r.protocol |= flags;
        if flags & self.st.r.protocol_mask != 0 && self.st.r.imsc & P_INT != 0 {
            ctx.service(IRQ_P);
        }
    }
    fn raise_error(&mut self, flags: u32, ctx: &mut Ctx) {
        self.st.r.errors |= flags;
        if flags & self.st.r.error_mask != 0 && self.st.r.imsc & ERR_INT != 0 {
            ctx.service(IRQ_ERR);
        }
    }
    fn raw_status(&self) -> u32 {
        let r = &self.st.r;
        let sum = |flags, bit| if flags != 0 { bit } else { 0 };
        r.requests
            | sum(r.errors & r.error_mask, ERR_INT)
            | sum(r.protocol & r.protocol_mask, P_INT)
    }
    /// BS and RnW.
    fn bus_status(&self) -> u32 {
        let read = self.st.packet.as_ref().is_some_and(Packet::reads);
        let bs = match (self.st.bus.owned, self.scl() && self.sda()) {
            (true, _) => 2,
            (false, true) => 0,
            (false, false) => 3,
        };
        bs | u32::from(read) << 2
    }

    fn rd(&mut self, word: u32, ctx: &mut Ctx) -> Result<u32, Fault> {
        if word == RXD && self.st.bpi.enabled() {
            return Ok(self.read_data(ctx));
        }
        self.pk(word)
    }
    fn pk(&self, word: u32) -> Result<u32, Fault> {
        if let Some(offset) = bus_interface(word) {
            return self.st.bpi.read(offset).unwrap_or(Err(Fault::Denied));
        }
        if !self.st.bpi.enabled() {
            return Err(Fault::Denied);
        }
        let r = &self.st.r;
        Ok(match word {
            CLC1 => r.clc1,
            ID => return unsupported("module identification: value not known"),
            RUNCTRL => r.run.into(),
            FDIVCFG => r.fdiv,
            FDIVHIGHCFG => r.fdiv_high,
            ADDRCFG => r.addrcfg,
            BUSSTAT => self.bus_status(),
            FIFOCFG => r.fifocfg,
            MRPSCTRL => r.mrps,
            RPSSTAT => r.rps,
            TPSCTRL => r.tps,
            FFSSTAT => (self.st.tx_fifo.len() + self.st.rx_fifo.len()) as u32,
            TIMCFG => r.timcfg,
            ERRIRQSM => r.error_mask,
            ERRIRQSS => r.errors,
            PIRQSM => r.protocol_mask,
            PIRQSS => r.protocol,
            RIS => self.raw_status(),
            IMSC => r.imsc,
            MIS => self.raw_status() & r.imsc,
            ENDDCTRL | ERRIRQSC | PIRQSC | ICR | ISR | TXD => 0,
            RXD => self.st.rx_fifo.front().copied().unwrap_or(0),
            GPCTL => r.pisel,
            _ => return Err(Fault::Denied),
        })
    }

    fn wr(&mut self, word: u32, value: u32, mask: u32, ctx: &mut Ctx) -> Result<(), Fault> {
        let who = ctx.requester();
        if let Some(offset) = bus_interface(word) {
            // CLC has no EDIS here. CLC1 has it.
            let value = if word == CLC { value & DISR } else { value };
            let result = self.st.bpi.write(offset, value, mask, who);
            match result.unwrap_or(Err(Fault::Denied))? {
                Outcome::Done => {}
                Outcome::Clock => self.retime(ctx),
                Outcome::Reset => self.reset_kernel(ctx),
            }
            return Ok(());
        }
        if !self.st.bpi.enabled() || !self.st.bpi.admits(who) {
            return Err(Fault::Denied);
        }
        let r = &mut self.st.r;
        match word {
            CLC1 if !who.supervisor || !who.endinit_open => return Err(Fault::Denied),
            CLC1 => {
                let new = merge(r.clc1, value, mask) & CLC1_RW;
                r.clc1 = new | (new & DISR) << 1;
                self.retime(ctx);
            }
            RUNCTRL => {
                let run = merge(r.run.into(), value, mask) & 1 != 0;
                if run && r.addrcfg & MNS == 0 {
                    return unsupported("I2C slave mode");
                }
                r.run = run;
                if !run {
                    self.stop(ctx);
                }
            }
            ENDDCTRL => self.end_data(value, ctx)?,
            FDIVCFG => r.fdiv = merge(r.fdiv, value, mask) & FDIV_RW,
            FDIVHIGHCFG => r.fdiv_high = merge(r.fdiv_high, value, mask) & FDIV_RW,
            ADDRCFG => {
                let new = merge(r.addrcfg, value, mask) & ADDRCFG_RW;
                if r.run && new & MNS == 0 {
                    return unsupported("I2C slave mode");
                }
                r.addrcfg = new;
            }
            FIFOCFG => {
                let new = merge(r.fifocfg, value, mask) & FIFOCFG_RW;
                if new & CRBC != 0 {
                    return unsupported("I2C FIFOCFG.CRBC");
                }
                if [0, 4, 8, 12].map(|lsb| field(new, lsb, 2)).contains(&3) {
                    return unsupported("I2C FIFOCFG reserved burst size or alignment");
                }
                r.fifocfg = new;
            }
            MRPSCTRL => r.mrps = merge(r.mrps, value, mask) & SIZE_RW,
            TPSCTRL => {
                r.tps = merge(r.tps, value, mask) & SIZE_RW;
                self.begin_packet(ctx)?;
            }
            TIMCFG => r.timcfg = merge(r.timcfg, value, mask) & TIMCFG_RW,
            ERRIRQSM => r.error_mask = merge(r.error_mask, value, mask) & ERRORS,
            ERRIRQSC => r.errors &= !value,
            PIRQSM => r.protocol_mask = merge(r.protocol_mask, value, mask) & PROTOCOL,
            PIRQSC => r.protocol &= !value,
            IMSC => r.imsc = merge(r.imsc, value, mask) & (REQUESTS | ERR_INT | P_INT),
            ICR => {
                r.requests &= !value;
                self.request(ctx);
            }
            ISR if value != 0 => return unsupported("I2C ISR interrupts by software"),
            ISR => {}
            TXD => self.write_data(value, ctx),
            GPCTL => {
                r.pisel = merge(r.pisel, value, mask) & 7;
                self.follow(ctx);
            }
            // BUSSTAT, FFSSTAT and the other status registers ignore a write.
            BUSSTAT | RPSSTAT | FFSSTAT | ERRIRQSS | PIRQSS | RIS | MIS => {}
            _ => return Err(Fault::Denied),
        }
        Ok(())
    }

    /// Ends the packet that runs, and releases both lines.
    fn stop(&mut self, ctx: &mut Ctx) {
        ctx.cancel(T_BUS);
        self.st.bus = Bus::default();
        self.st.packet = None;
        self.st.aborted = false;
        self.st.tx_fifo.clear();
        self.st.rx_fifo.clear();
        self.st.r.requests = 0;
        self.st.pins.set(PORT_SCL, true, ctx);
        self.st.pins.set(PORT_SDA, true, ctx);
    }
    fn retime(&mut self, ctx: &mut Ctx) {
        let clc1 = self.st.r.clc1;
        let runs = self.st.bpi.enabled() && clc1 & DISS == 0;
        let rate = self.st.rate.filter(|_| runs);
        let rate = rate.and_then(|r| r.divided_by(field(clc1, 8, 8).into()));
        self.st.time.change(ctx.now(), rate);
        self.reschedule(ctx);
    }
    fn reset_kernel(&mut self, ctx: &mut Ctx) {
        self.st.r = Registers::default();
        self.stop(ctx);
        self.st.bpi.kernel_reset();
        self.retime(ctx);
    }
}

fn bus_interface(word: u32) -> Option<u32> {
    let found = BUS_INTERFACE.iter().find(|(offset, _)| *offset == word);
    found.map(|(_, common)| *common)
}

impl Peripheral for I2c {
    fn port(&self, name: &str) -> Option<Port> {
        let first = match name.get(..3)? {
            "SCL" => (PORT_SCL, PORT_SCLA),
            "SDA" => (PORT_SDA, PORT_SDAA),
            _ => return None,
        };
        match name.as_bytes().get(3..)? {
            [] => Some(first.0),
            [letter @ b'A'..=b'H'] => Some(Port(first.1.0 + u16::from(letter - b'A'))),
            _ => None,
        }
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        match name {
            "DTR" => Some(IRQ_DTR),
            "ERR" => Some(IRQ_ERR),
            "P" => Some(IRQ_P),
            _ => None,
        }
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::I2c]
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        self.reset_kernel(ctx);
        if kind != ResetKind::Module {
            self.st.bpi = Bpi::default();
        }
        self.retime(ctx);
    }
    word_registers!();
    fn steady(&self, offset: u32, _width: Width) -> bool {
        offset & !3 != RXD
    }
    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        if token == T_BUS {
            self.step_due(ctx);
        }
    }
    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        if clock == Clock::I2c {
            self.st.rate = rate;
            self.retime(ctx);
        }
    }
    fn input(&mut self, port: Port, level: Logic, ctx: &mut Ctx) {
        let Some(index) = port.0.checked_sub(PORT_SCLA.0).filter(|i| *i < 16) else {
            return;
        };
        let bit = 1 << index;
        // A floating clock has no edge. A floating data line reads high.
        let floating = index >= 8 || self.st.inputs & bit != 0;
        if level.known().unwrap_or(floating) {
            self.st.inputs |= bit;
        } else {
            self.st.inputs &= !bit;
        }
        self.follow(ctx);
    }
    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::{Modeled, Partial, Unsupported};
        let entry = |feature: &str, status, note: &str| Capability {
            feature: format!("I2C {feature}"),
            status,
            note: note.into(),
        };
        vec![
            entry(
                "master",
                Modeled,
                "iLLD IfxI2c_I2c up to 400 kbit/s: packets, repeated start, missing acknowledge, \
                 clock stretching. Author's knowledge, as the family manual is not available \
                 locally: a packet starts when its first word is in the FIFO, the clock is high \
                 for half of the period, data changes in the middle of the low phase. TIMCFG has \
                 no effect",
            ),
            entry(
                "FIFO requests",
                Partial,
                "Eight words. Bursts of one word raise single requests. A request appears only \
                 after the last one was cleared. These are the author's knowledge. Flow control \
                 has to be on, and CRBC off",
            ),
            entry(
                "multiple masters",
                Partial,
                "Lost arbitration is found in data bits and at a repeated start. Start and stop \
                 conditions of other masters are not followed: BUSSTAT shows levels only",
            ),
            entry(
                "access protection",
                Partial,
                "ENDINIT for CLC, CLC1 and the kernel reset, and ACCEN0. The iLLD opens ENDINIT for \
                 FDIVCFG and TIMCFG too, the model does not ask for it",
            ),
            entry(
                "slave mode, high speed mode, SETRSC, interrupts by software",
                Unsupported,
                "An access that enables one fails",
            ),
            entry(
                "module identification",
                Unsupported,
                "The value of ID and MODID has no local source",
            ),
        ]
    }
}
