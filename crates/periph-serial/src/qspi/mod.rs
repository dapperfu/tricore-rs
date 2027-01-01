//! QSPI: SPI master and slave with a configuration for every data block, on real pins.

mod master;
mod regs;
mod slave;

use crate::bpi::{Bpi, Outcome};
use crate::fifo::MoveMode;
use crate::regs::{Fault, field, merge, unsupported, word_registers};
use crate::timeline::Timeline;
use crate::wave::Pins;
use master::{Master, Phase};
use regs::*;
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use sim_nets::Logic;
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, IrqLine, Peripheral, Port, ResetKind, Token,
};
use slave::Slave;
use std::collections::VecDeque;
use tricore_memory::Width;

pub const PORT_SCLK: Port = Port(0);
pub const PORT_MTSR: Port = Port(1);
/// The data output of a slave.
pub const PORT_MRST: Port = Port(2);
/// SLSO0. The outputs up to SLSO15 follow.
pub const PORT_SLSO0: Port = Port(8);
/// MRSTA. The inputs up to MRSTH follow.
pub const PORT_MRSTA: Port = Port(32);
pub const PORT_MTSRA: Port = Port(40);
pub const PORT_SCLKA: Port = Port(48);
pub const PORT_SLSIA: Port = Port(56);
/// Inputs without a function here: the negative pad of a differential input, whose receiver
/// belongs to the positive pad, and the high speed capture inputs.
pub const PORT_UNUSED: Port = Port(64);

pub const IRQ_TX: IrqLine = IrqLine(0);
pub const IRQ_RX: IrqLine = IrqLine(1);
pub const IRQ_ERR: IrqLine = IrqLine(2);
pub const IRQ_PT: IrqLine = IrqLine(3);
pub const IRQ_U: IrqLine = IrqLine(4);

const T_MASTER: Token = Token(0);

/// Entries of each FIFO: IFXQSPI_HWFIFO_DEPTH.
const DEPTH: usize = 4;

/// What GLOBALCON1.PT1 and PT2 select.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Transition {
    EndOfWait = 0,
    StartOfFrame = 2,
    TransmitBufferEmptied = 3,
    ReceiveBufferFilled = 4,
    EndOfFrame = 5,
    StartOfExpect = 6,
    EndOfExpect = 7,
}
/// Every clock pulse. The model does not count them one by one.
const PT_CLOCK: u32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Entry {
    Config(u32),
    Data(u32),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Registers {
    pisel: u32,
    globalcon: u32,
    globalcon1: u32,
    bacon: u32,
    econ: [u32; 8],
    /// The flags of STATUS.
    flags: u32,
    ssoc: u32,
    xxlcon: u32,
    mc: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct State {
    bpi: Bpi,
    r: Registers,
    tx_fifo: VecDeque<Entry>,
    rx_fifo: VecDeque<u32>,
    /// Data words until MIXENTRY takes the next configuration.
    mixed_words: u32,
    /// fQSPI without CLC.
    rate: Option<Rate>,
    time: Timeline,
    pins: Pins,
    /// Levels of the inputs from MRSTA to SLSIH.
    inputs: u32,
    master: Master,
    slave: Slave,
}

/// Purpose: Model QSPI so that iLLD drivers communicate over configured pads.
/// Rationale: The clock and data edges of a word are computed when it starts. Samples need no
/// events of their own.
/// Assumptions: The family manual is not available locally. What the iLLD and the data sheet do
/// not show is the author's knowledge, and `capabilities` names it.
/// Requirements: None
/// Plans: 76@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD TC3xx, IfxQspi_regdef.h and the drivers SpiMaster and SpiSlave; TC37x data
/// sheet, figures 3-14 and 3-15
#[derive(Clone, Debug)]
pub struct Qspi {
    st: State,
}

impl Default for Qspi {
    fn default() -> Self {
        Self::new()
    }
}

impl Qspi {
    pub fn new() -> Self {
        Qspi {
            st: State {
                bpi: Bpi::default(),
                r: Registers::default(),
                tx_fifo: VecDeque::new(),
                rx_fifo: VecDeque::new(),
                mixed_words: 0,
                rate: None,
                time: Timeline::new(SimTime::ZERO, None),
                pins: Pins::default(),
                inputs: u32::MAX,
                master: Master::default(),
                slave: Slave::default(),
            },
        }
    }

    fn globalcon(&self, bit: u32) -> bool {
        self.st.r.globalcon & bit != 0
    }
    fn is_slave(&self) -> bool {
        // The write of PWM mode has been rejected, so bit 26 decides.
        field(self.st.r.globalcon, 25, 2) >= 2
    }
    fn bacon(&self) -> Bacon {
        Bacon(self.st.r.bacon)
    }
    fn econ(&self, channel: u32) -> Econ {
        let econ = self.st.r.econ.get(channel as usize % 8);
        Econ(econ.copied().unwrap_or(0))
    }
    /// Level of input `index` of the group that starts at `first`.
    fn input_level(&self, first: Port, index: u32) -> bool {
        let bit = u32::from(first.0 - PORT_MRSTA.0) + index;
        self.st.inputs.checked_shr(bit).unwrap_or(0) & 1 != 0
    }

    /// Sets flags and requests service for those that are enabled.
    fn raise(&mut self, flags: u32, ctx: &mut Ctx) {
        self.st.r.flags |= flags;
        // The enable bits of GLOBALCON1 lie at the places of the flags.
        let enabled = flags & self.st.r.globalcon1;
        let groups = [
            (TXF, IRQ_TX),
            (RXF, IRQ_RX),
            (ERRORS, IRQ_ERR),
            (PT1F | PT2F, IRQ_PT),
            (USRF, IRQ_U),
        ];
        for (_, line) in groups.into_iter().filter(|(g, _)| enabled & g != 0) {
            ctx.service(line);
        }
    }
    fn transition(&mut self, event: Transition, ctx: &mut Ctx) {
        let selected = |lsb| field(self.st.r.globalcon1, lsb, 3) == event as u32;
        let (first, second) = (selected(20), selected(23));
        if first {
            self.raise(PT1F, ctx);
            if self.bacon().user_interrupt() {
                self.raise(USRF, ctx);
            }
        }
        if second {
            self.raise(PT2F, ctx);
        }
    }

    fn tx_mode(&self) -> MoveMode {
        // The write of a reserved mode has been rejected.
        MoveMode::new(field(self.st.r.globalcon1, 26, 2)).unwrap_or(MoveMode::Combined)
    }
    fn rx_mode(&self) -> MoveMode {
        MoveMode::new(field(self.st.r.globalcon1, 28, 2)).unwrap_or(MoveMode::Combined)
    }
    fn take_entry(&mut self, ctx: &mut Ctx) -> Option<Entry> {
        let before = self.st.tx_fifo.len();
        let entry = self.st.tx_fifo.pop_front()?;
        let threshold = field(self.st.r.globalcon1, 16, 2) as usize;
        if self
            .tx_mode()
            .refill_after_take(before, before - 1, threshold, DEPTH)
        {
            self.raise(TXF, ctx);
        }
        Some(entry)
    }
    /// Moves configurations at the head of the FIFO to BACON.
    fn load_configuration(&mut self, ctx: &mut Ctx) {
        while let Some(Entry::Config(bacon)) = self.st.tx_fifo.front().copied() {
            self.st.r.bacon = bacon;
            self.take_entry(ctx);
        }
    }
    fn take_data(&mut self, ctx: &mut Ctx) -> Option<u32> {
        let Some(Entry::Data(_)) = self.st.tx_fifo.front() else {
            return None;
        };
        match self.take_entry(ctx) {
            Some(Entry::Data(word)) => {
                self.transition(Transition::TransmitBufferEmptied, ctx);
                Some(word)
            }
            _ => None,
        }
    }
    fn data_waits(&self) -> bool {
        matches!(self.st.tx_fifo.front(), Some(Entry::Data(_)))
    }
    fn put_entry(&mut self, entry: Entry, ctx: &mut Ctx) {
        if self.st.tx_fifo.len() >= DEPTH {
            return self.raise(E_TX_OVERFLOW, ctx);
        }
        self.st.mixed_words = match entry {
            Entry::Config(bacon) => Bacon(bacon).bits(self.st.r.xxlcon).div_ceil(32),
            Entry::Data(_) => self.st.mixed_words.saturating_sub(1),
        };
        self.st.tx_fifo.push_back(entry);
        if self
            .tx_mode()
            .refill_after_write(self.st.tx_fifo.len(), DEPTH)
        {
            self.raise(TXF, ctx);
        }
        self.feed(ctx);
    }
    /// The FIFO, the mode or the clock changed.
    fn feed(&mut self, ctx: &mut Ctx) {
        if self.is_slave() {
            self.feed_slave(ctx);
        } else {
            self.run_master(ctx);
        }
    }
    fn deliver(&mut self, word: u32, ctx: &mut Ctx) {
        let before = self.st.rx_fifo.len();
        if before >= DEPTH {
            return self.raise(E_RX_OVERFLOW, ctx);
        }
        self.st.rx_fifo.push_back(word);
        let threshold = field(self.st.r.globalcon1, 18, 2) as usize;
        if self
            .rx_mode()
            .drain_after_put(before, before + 1, threshold)
        {
            self.raise(RXF, ctx);
        }
        self.transition(Transition::ReceiveBufferFilled, ctx);
    }
    fn read_data(&mut self, ctx: &mut Ctx) -> u32 {
        let Some(word) = self.st.rx_fifo.pop_front() else {
            self.raise(E_RX_UNDERFLOW, ctx);
            return 0;
        };
        if self.rx_mode().drain_after_read(self.st.rx_fifo.len()) {
            self.raise(RXF, ctx);
        }
        word
    }

    fn status(&self) -> u32 {
        self.st.r.flags
            | (self.st.tx_fifo.len() as u32) << 16
            | (self.st.rx_fifo.len() as u32) << 19
            | self.bacon().channel() << 22
            | self.phase() << 28
    }
    fn phase(&self) -> u32 {
        if self.is_slave() {
            return if self.st.slave.selected() {
                Phase::Data as u32
            } else {
                0
            };
        }
        self.st.master.phase as u32
    }

    fn rd(&mut self, word: u32, ctx: &mut Ctx) -> Result<u32, Fault> {
        if word == RXEXIT && self.st.bpi.enabled() {
            return Ok(self.read_data(ctx));
        }
        self.pk(word)
    }
    fn pk(&self, word: u32) -> Result<u32, Fault> {
        if let Some(result) = self.st.bpi.read(word) {
            return result;
        }
        if !self.st.bpi.enabled() {
            return Err(Fault::Denied);
        }
        let r = &self.st.r;
        Ok(match word {
            PISEL => r.pisel,
            GLOBALCON => r.globalcon,
            GLOBALCON1 => r.globalcon1,
            BACON => r.bacon,
            ECON0..=ECON7 => self.econ((word - ECON0) / 4).0,
            STATUS => self.status(),
            STATUS1 => return unsupported("QSPI STATUS1 bit count and baud rate detection"),
            SSOC => r.ssoc,
            FLAGSCLEAR | MIXENTRY | BACONENTRY | DATAENTRY0..=DATAENTRY7 | MCCON => 0,
            XXLCON => r.xxlcon,
            RXEXIT | RXEXITD => self.st.rx_fifo.front().copied().unwrap_or(0),
            MC => r.mc,
            CAPCON => return unsupported("QSPI CAPCON high speed capture"),
            _ => return Err(Fault::Denied),
        })
    }

    fn wr(&mut self, word: u32, value: u32, mask: u32, ctx: &mut Ctx) -> Result<(), Fault> {
        if let Some(result) = self.st.bpi.write(word, value, mask, ctx.requester()) {
            match result? {
                Outcome::Done => {}
                Outcome::Clock => self.retime(ctx),
                Outcome::Reset => self.reset_kernel(ctx),
            }
            return Ok(());
        }
        if !self.st.bpi.enabled() || !self.st.bpi.admits(ctx.requester()) {
            return Err(Fault::Denied);
        }
        let r = &mut self.st.r;
        match word {
            PISEL => {
                self.st.master.settle(ctx.now(), self.master_input());
                let r = &mut self.st.r;
                r.pisel = merge(r.pisel, value, mask) & PISEL_RW;
                self.follow(ctx);
            }
            GLOBALCON => self.write_globalcon(value, mask, ctx)?,
            GLOBALCON1 => {
                let new = merge(r.globalcon1, value, mask) & GLOBALCON1_RW;
                if [26, 28].map(|lsb| field(new, lsb, 2)).contains(&3) {
                    return unsupported("QSPI GLOBALCON1 reserved FIFO mode");
                }
                let counts = |enable, lsb| new & enable != 0 && field(new, lsb, 3) == PT_CLOCK;
                if counts(PT1F, 20) || counts(PT2F, 23) {
                    return unsupported("QSPI phase transition interrupt for each clock pulse");
                }
                r.globalcon1 = new;
            }
            ECON0..=ECON7 => {
                if let Some(econ) = r.econ.get_mut(((word - ECON0) / 4) as usize) {
                    let new = merge(*econ, value, mask);
                    if field(new, 30, 2) != 0 {
                        return unsupported("QSPI ECON.BE byte permutation");
                    }
                    *econ = new & 0x7FFF;
                }
            }
            SSOC => {
                r.ssoc = merge(r.ssoc, value, mask);
                self.update_selects(ctx);
            }
            FLAGSCLEAR => r.flags &= !value,
            XXLCON => r.xxlcon = merge(r.xxlcon, value, mask) & 0xFFFF,
            MIXENTRY if self.st.mixed_words > 0 => self.put_entry(Entry::Data(value), ctx),
            MIXENTRY | BACONENTRY => self.put_entry(Entry::Config(value), ctx),
            DATAENTRY0..=DATAENTRY7 => self.put_entry(Entry::Data(value), ctx),
            MC => r.mc = merge(r.mc, value, mask) & 0x1FFF,
            MCCON if value != 0 => return unsupported("QSPI MCCON move counter"),
            MCCON => {}
            STATUS => return unsupported("QSPI STATUS write"),
            CAPCON => return unsupported("QSPI CAPCON high speed capture"),
            _ => return Err(Fault::Denied),
        }
        Ok(())
    }

    fn write_globalcon(&mut self, value: u32, mask: u32, ctx: &mut Ctx) -> Result<(), Fault> {
        let new = merge(self.st.r.globalcon, value, mask);
        let refused = [
            (SI, "QSPI GLOBALCON.SI status injection"),
            (DEL0, "QSPI GLOBALCON.DEL0 delayed mode"),
            (SRF, "QSPI GLOBALCON.SRF stop on a full receive FIFO"),
            (AREN, "QSPI GLOBALCON.AREN reset on a baud rate error"),
        ];
        if let Some((_, what)) = refused.iter().find(|(bit, _)| new & bit != 0) {
            return unsupported(*what);
        }
        if field(new, 25, 2) == 1 {
            return unsupported("QSPI GLOBALCON.MS pulse width modulation");
        }
        if value & RESET_REGISTERS != 0 {
            self.st.r = Registers::default();
        }
        if value & RESET_MACHINE != 0 || (new ^ self.st.r.globalcon) & 2 << 25 != 0 {
            self.stop(ctx);
        }
        if value & RESET_MACHINE != 0 {
            self.st.tx_fifo.clear();
            self.st.rx_fifo.clear();
            self.st.mixed_words = 0;
        }
        self.st.r.globalcon = new & GLOBALCON_RW;
        self.update_selects(ctx);
        self.follow(ctx);
        self.feed(ctx);
        Ok(())
    }

    /// Ends the frame that runs.
    fn stop(&mut self, ctx: &mut Ctx) {
        ctx.cancel(T_MASTER);
        self.st.master = Master::default();
        self.st.slave = Slave::default();
        self.update_selects(ctx);
        self.idle_pins(ctx);
    }
    fn retime(&mut self, ctx: &mut Ctx) {
        self.settle(ctx);
        let rate = self.st.rate.filter(|_| self.st.bpi.enabled());
        self.st.time.change(ctx.now(), rate);
        self.st.master.retime(self.st.time);
        ctx.cancel(T_MASTER);
        self.feed(ctx);
    }
    /// The kernel reset and every wider reset leave the same kernel state.
    fn reset_kernel(&mut self, ctx: &mut Ctx) {
        self.st.r = Registers::default();
        self.st.tx_fifo.clear();
        self.st.rx_fifo.clear();
        self.st.mixed_words = 0;
        self.stop(ctx);
        self.st.bpi.kernel_reset();
    }
}

impl Peripheral for Qspi {
    fn port(&self, name: &str) -> Option<Port> {
        // Both pads of a differential output carry the same signal. The pad inverts it.
        match name {
            "SCLK" | "SCLKP" | "SCLKN" => return Some(PORT_SCLK),
            "MTSR" | "MTSRP" | "MTSRN" => return Some(PORT_MTSR),
            "MRST" | "MRSTP" | "MRSTN" => return Some(PORT_MRST),
            "HSICINA" | "HSICINB" => return Some(PORT_UNUSED),
            _ => {}
        }
        if let Some(n) = name.strip_prefix("SLSO") {
            let n: u16 = n.parse().ok().filter(|n| *n < 16)?;
            return Some(Port(PORT_SLSO0.0 + n));
        }
        let groups = [
            ("MRST", PORT_MRSTA),
            ("MTSR", PORT_MTSRA),
            ("SCLK", PORT_SCLKA),
            ("SLSI", PORT_SLSIA),
        ];
        groups.into_iter().find_map(|(prefix, first)| {
            let (letter, pair) = match name.strip_prefix(prefix)?.as_bytes() {
                [letter] => (letter, b'P'),
                [letter, pair @ (b'P' | b'N')] => (letter, *pair),
                _ => return None,
            };
            let index = letter.checked_sub(b'A').filter(|i| *i < 8)?;
            Some(match pair {
                b'N' => PORT_UNUSED,
                _ => Port(first.0 + u16::from(index)),
            })
        })
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        match name {
            "TX" => Some(IRQ_TX),
            "RX" => Some(IRQ_RX),
            "ERR" => Some(IRQ_ERR),
            "PT" => Some(IRQ_PT),
            "U" => Some(IRQ_U),
            _ => None,
        }
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Qspi]
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        self.reset_kernel(ctx);
        if kind != ResetKind::Module {
            self.st.bpi = Bpi::default();
        }
    }
    word_registers!();
    fn steady(&self, offset: u32, _width: Width) -> bool {
        offset & !3 != RXEXIT
    }
    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        if token == T_MASTER {
            self.run_master(ctx);
        }
    }
    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        if clock == Clock::Qspi {
            self.st.rate = rate;
            self.retime(ctx);
        }
    }
    fn input(&mut self, port: Port, level: Logic, ctx: &mut Ctx) {
        let Some(index) = port.0.checked_sub(PORT_MRSTA.0).filter(|i| *i < 32) else {
            return;
        };
        self.settle(ctx);
        let bit = 1 << index;
        // A floating clock has no edge. Other floating inputs read high.
        let clock = (PORT_SCLKA.0..PORT_SLSIA.0).contains(&port.0);
        let floating = !clock || self.st.inputs & bit != 0;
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
            feature: format!("QSPI {feature}"),
            status,
            note: note.into(),
        };
        vec![
            entry(
                "master",
                Modeled,
                "iLLD IfxQspi_SpiMaster: short, long, continuous and XXL blocks. Author's \
                 knowledge, as the family manual is not available locally: the idle delay applies \
                 twice (IDLEA, IDLEB), blocks of one frame are separated by trail and lead delay, \
                 an empty FIFO within a frame stops the clock in the expect phase",
            ),
            entry(
                "slave",
                Partial,
                "iLLD IfxQspi_SpiSlave. SLSI is active low. No parity, no blocks above 32 bits, no \
                 baud rate and spike detection",
            ),
            entry(
                "FIFO service requests",
                Modeled,
                "The iLLD names the thresholds and modes. Their exact conditions are the author's \
                 knowledge",
            ),
            entry(
                "phase transitions",
                Partial,
                "All events except the one for each clock pulse. The moment of each is the \
                 author's knowledge",
            ),
            entry(
                "status",
                Partial,
                "STATUS.RPV and TPV and XXLCON.BYTECOUNT read as zero. No STATUS1",
            ),
            entry(
                "differential pads",
                Modeled,
                "The N output has the port of the P output: its pad source needs `complement`. N \
                 inputs have no effect",
            ),
            entry(
                "access protection",
                Partial,
                "ENDINIT and ACCEN0. Which registers need them is the author's knowledge",
            ),
            entry(
                "move counter, high speed capture, pulse width modulation, delayed mode, status \
                 injection, byte permutation, stop on a full receive FIFO",
                Unsupported,
                "An access that enables one fails",
            ),
            entry(
                "module identification, debug suspend",
                Unsupported,
                "The value of ID has no local source. OCS has no effect without a debugger",
            ),
        ]
    }
}
