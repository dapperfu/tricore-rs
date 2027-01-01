//! ASCLIN: asynchronous serial, SPI master and LIN, on real pins.

mod lin;
mod regs;
mod rx;
mod tx;

use crate::bpi::{Bpi, Outcome};
use crate::character::{CharacterFormat, Parity};
use crate::fifo::MoveMode;
use crate::regs::{Fault, field, merge, unsupported, word_registers};
use crate::sampler::Sampler;
use crate::timeline::Timeline;
use crate::wave::Pins;
use lin::Lin;
use regs::*;
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use sim_nets::Logic;
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, IrqLine, Peripheral, Port, ResetKind, Token,
};
use std::collections::VecDeque;
use tricore_memory::Width;
use tx::Tx;

pub const PORT_TX: Port = Port(0);
pub const PORT_SCLK: Port = Port(1);
pub const PORT_SLSO: Port = Port(2);
pub const PORT_RTS: Port = Port(3);
/// RXA. The inputs up to RXH follow.
pub const PORT_RXA: Port = Port(8);
/// CTSA. The inputs up to CTSD follow.
pub const PORT_CTSA: Port = Port(16);

pub const IRQ_TX: IrqLine = IrqLine(0);
pub const IRQ_RX: IrqLine = IrqLine(1);
pub const IRQ_ERR: IrqLine = IrqLine(2);

const T_TX: Token = Token(0);
const T_RX: Token = Token(1);
const T_FILTER: Token = Token(2);
const T_COLLISION: Token = Token(3);
const T_BREAK: Token = Token(4);
const T_HEADER: Token = Token(5);
const T_RESPONSE: Token = Token(6);

/// Bytes in each FIFO. The iLLD handlers rely on it.
const DEPTH: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Init,
    Asc,
    Spi,
    Lin,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Registers {
    iocr: u32,
    txfifocon: u32,
    rxfifocon: u32,
    bitcon: u32,
    framecon: u32,
    datcon: u32,
    brg: u32,
    brd: u32,
    lin_con: u32,
    btimer: u32,
    htimer: u32,
    flags: u32,
    enable: u32,
    csr: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct State {
    bpi: Bpi,
    r: Registers,
    tx_fifo: VecDeque<u8>,
    rx_fifo: VecDeque<u8>,
    /// fASCLINF and fASCLINS from their start.
    fast: (SimTime, Option<Rate>),
    slow: (SimTime, Option<Rate>),
    pins: Pins,
    /// Levels of RXA to RXH.
    rx_in: u8,
    cts_in: [Logic; 4],
    /// The selected receive input behind the glitch filter.
    line: bool,
    tx: Option<Tx>,
    /// The earliest start of the next frame, without the idle delay.
    free: Option<(Timeline, u64)>,
    rx: Option<Sampler>,
    lin: Lin,
}

/// Purpose: Model ASCLIN so that iLLD drivers communicate over configured pads.
/// Rationale: A frame is computed when it starts. Events happen only at level changes and at
/// the end of a frame.
/// Assumptions: The family manual is not available locally. What the iLLD does not show is the
/// author's knowledge, and `capabilities` names it.
/// Requirements: None
/// Plans: 76@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD TC3xx, IfxAsclin_regdef.h and the drivers Asc, Spi and Lin
#[derive(Clone, Debug)]
pub struct Asclin {
    st: State,
}

impl Default for Asclin {
    fn default() -> Self {
        Self::new()
    }
}

impl Asclin {
    pub fn new() -> Self {
        Asclin {
            st: State {
                bpi: Bpi::default(),
                r: Registers::default(),
                tx_fifo: VecDeque::new(),
                rx_fifo: VecDeque::new(),
                fast: (SimTime::ZERO, None),
                slow: (SimTime::ZERO, None),
                pins: Pins::default(),
                rx_in: u8::MAX,
                cts_in: [Logic::HighZ; 4],
                line: true,
                tx: None,
                free: None,
                rx: None,
                lin: Lin::default(),
            },
        }
    }

    fn mode(&self) -> Mode {
        match field(self.st.r.framecon, 16, 2) {
            0 => Mode::Init,
            1 => Mode::Asc,
            2 => Mode::Spi,
            _ => Mode::Lin,
        }
    }
    fn framecon(&self, bit: u32) -> bool {
        self.st.r.framecon & bit != 0
    }
    fn lin_con(&self, bit: u32) -> bool {
        self.st.r.lin_con & bit != 0
    }

    /// fA, the clock that CSR selects, from its start.
    fn source(&self) -> Timeline {
        let (start, rate) = match field(self.st.r.csr, 0, 5) {
            2 => self.st.fast,
            4 => self.st.slow,
            _ => (SimTime::ZERO, None),
        };
        Timeline::new(start, rate.filter(|_| self.st.bpi.enabled()))
    }
    fn source_rate(&self) -> Option<Rate> {
        let rate = match field(self.st.r.csr, 0, 5) {
            2 => self.st.fast.1,
            4 => self.st.slow.1,
            _ => None,
        };
        rate.filter(|_| self.st.bpi.enabled())
    }
    fn prescaler(&self) -> u64 {
        u64::from(field(self.st.r.bitcon, 0, 12)) + 1
    }
    /// fOVS, the oversampling clock. One tick of every frame.
    fn ticks(&self) -> Option<Rate> {
        let (den, num) = (field(self.st.r.brg, 0, 12), field(self.st.r.brg, 16, 12));
        self.source_rate()?
            .scale(u64::from(num), u64::from(den) * self.prescaler())
    }
    /// Ticks of one bit.
    fn period(&self) -> u64 {
        u64::from(field(self.st.r.bitcon, 16, 4)) + 1
    }
    fn sample_point(&self) -> u64 {
        u64::from(field(self.st.r.bitcon, 24, 4))
    }
    /// The reason why the bit timing or the frame has no defined meaning.
    fn misconfigured(&self) -> Option<&'static str> {
        if self.period() < 4 {
            return Some("ASCLIN BITCON.OVERSAMPLING below 3");
        }
        if self.sample_point() == 0 || self.sample_point() > self.period() {
            return Some("ASCLIN BITCON.SAMPLEPOINT outside the bit");
        }
        let stop = field(self.st.r.framecon, 9, 3);
        if stop == 0 && matches!(self.mode(), Mode::Asc | Mode::Lin) {
            return Some("ASCLIN FRAMECON.STOP of zero");
        }
        None
    }
    fn idle_ticks(&self) -> u64 {
        u64::from(field(self.st.r.framecon, 6, 3)) * self.period()
    }
    fn data_bits(&self) -> u8 {
        field(self.st.r.datcon, 0, 4) as u8 + 1
    }
    /// The frame of one character. LIN has a fixed one.
    fn character(&self) -> CharacterFormat {
        let stop_bits = field(self.st.r.framecon, 9, 3) as u8;
        if self.mode() == Mode::Lin {
            return CharacterFormat {
                stop_bits,
                ..CharacterFormat::EIGHT_N_ONE
            };
        }
        let odd = if self.framecon(ODD) {
            Parity::Odd
        } else {
            Parity::Even
        };
        CharacterFormat {
            data_bits: self.data_bits(),
            parity: self.framecon(PEN).then_some(odd),
            stop_bits,
            msb_first: self.framecon(MSB),
        }
    }

    /// Sets flags and requests service for those that are enabled.
    fn raise(&mut self, flags: u32, ctx: &mut Ctx) {
        self.st.r.flags |= flags;
        let enabled = flags & self.st.r.enable;
        for (group, line) in [(TX_GROUP, IRQ_TX), (RX_GROUP, IRQ_RX), (ERR_GROUP, IRQ_ERR)] {
            if enabled & group != 0 {
                ctx.service(line);
            }
        }
    }

    /// Bytes per bus access: INW and OUTW.
    fn bus_width(con: u32) -> Result<usize, Fault> {
        match field(con, 6, 2) {
            0 => unsupported("ASCLIN FIFO access with a width of zero bytes"),
            1 => Ok(1),
            2 => Ok(2),
            _ => Ok(4),
        }
    }
    fn move_mode(con: u32) -> MoveMode {
        // The write of a reserved mode has been rejected.
        MoveMode::new(field(con, 4, 2)).unwrap_or(MoveMode::Combined)
    }
    fn level(con: u32) -> usize {
        field(con, 8, 4) as usize
    }

    fn write_data(&mut self, data: u32, ctx: &mut Ctx) -> Result<(), Fault> {
        let width = Self::bus_width(self.st.r.txfifocon)?;
        if self.st.tx_fifo.len() + width > DEPTH {
            self.raise(TFO, ctx);
            return Ok(());
        }
        let bytes = data.to_le_bytes();
        self.st.tx_fifo.extend(bytes.iter().take(width));
        if Self::move_mode(self.st.r.txfifocon).refill_after_write(self.st.tx_fifo.len(), DEPTH) {
            self.raise(TFL, ctx);
        }
        self.kick(ctx);
        Ok(())
    }
    fn front(&self, width: usize) -> u32 {
        let bytes = self.st.rx_fifo.iter().take(width).enumerate();
        bytes.fold(0, |word, (i, b)| word | u32::from(*b) << (8 * i))
    }
    fn read_data(&mut self, ctx: &mut Ctx) -> Result<u32, Fault> {
        let width = Self::bus_width(self.st.r.rxfifocon)?;
        let data = self.front(width);
        let have = self.st.rx_fifo.len().min(width);
        self.st.rx_fifo.drain(..have);
        if have < width {
            self.raise(RFU, ctx);
        } else if Self::move_mode(self.st.r.rxfifocon).drain_after_read(self.st.rx_fifo.len()) {
            self.raise(RFL, ctx);
        }
        self.update_rts(ctx);
        Ok(data)
    }

    fn rd(&mut self, word: u32, ctx: &mut Ctx) -> Result<u32, Fault> {
        if word == RXDATA && self.st.bpi.enabled() {
            return self.read_data(ctx);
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
            IOCR => {
                let monitors = (self.raw_line(), self.st.pins.level(PORT_TX));
                r.iocr | u32::from(monitors.0) << 30 | u32::from(monitors.1) << 31
            }
            TXFIFOCON => r.txfifocon | (self.st.tx_fifo.len() as u32) << 16,
            RXFIFOCON => r.rxfifocon | (self.st.rx_fifo.len() as u32) << 16,
            BITCON => r.bitcon,
            FRAMECON => r.framecon,
            DATCON => r.datcon,
            BRG => r.brg,
            BRD => r.brd,
            LIN_CON => r.lin_con,
            LIN_BTIMER => r.btimer,
            LIN_HTIMER => r.htimer,
            FLAGS => r.flags,
            FLAGSSET | FLAGSCLEAR | TXDATA => 0,
            FLAGSENABLE => r.enable,
            RXDATA | RXDATAD => self.front(Self::bus_width(r.rxfifocon)?),
            CSR => r.csr | u32::from(r.csr != 0) << 31,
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
            IOCR => {
                r.iocr = merge(r.iocr, value, mask) & IOCR_RW;
                self.idle_pins(ctx);
                self.update_rts(ctx);
                self.input_changed(ctx);
                self.kick(ctx);
            }
            TXFIFOCON => {
                let new = merge(r.txfifocon, value, mask);
                if MoveMode::new(field(new, 4, 2)).is_none() {
                    return unsupported("ASCLIN TXFIFOCON.FM reserved mode");
                }
                r.txfifocon = new & FIFOCON_RW;
                if new & FLUSH != 0 {
                    self.st.tx_fifo.clear();
                }
                self.kick(ctx);
            }
            RXFIFOCON => {
                let new = merge(r.rxfifocon, value, mask);
                if MoveMode::new(field(new, 4, 2)).is_none() {
                    return unsupported("ASCLIN RXFIFOCON.FM reserved mode");
                }
                if new & BUF != 0 {
                    return unsupported("ASCLIN RXFIFOCON.BUF single stage receive buffer");
                }
                r.rxfifocon = new & FIFOCON_RW;
                if new & FLUSH != 0 {
                    self.st.rx_fifo.clear();
                }
                self.update_rts(ctx);
            }
            BITCON => {
                r.bitcon = merge(r.bitcon, value, mask) & BITCON_RW;
                self.retime(ctx);
            }
            FRAMECON => {
                let before = self.mode();
                let r = &mut self.st.r;
                r.framecon = merge(r.framecon, value, mask) & FRAMECON_RW;
                if self.mode() != before {
                    self.stop(ctx);
                }
                self.kick(ctx);
            }
            DATCON => r.datcon = merge(r.datcon, value, mask) & DATCON_RW,
            BRG => {
                r.brg = merge(r.brg, value, mask) & BRG_RW;
                self.retime(ctx);
            }
            BRD => r.brd = merge(r.brd, value, mask) & 0xFFFF,
            LIN_CON => {
                let new = merge(r.lin_con, value, mask);
                if new & ABD != 0 {
                    return unsupported("ASCLIN LIN.CON.ABD automatic baud rate detection");
                }
                r.lin_con = new & (CSI | CSEN | MS);
            }
            LIN_BTIMER => r.btimer = merge(r.btimer, value, mask) & 0x3F,
            LIN_HTIMER => r.htimer = merge(r.htimer, value, mask) & 0xFF,
            FLAGSSET => {
                if value & TWRQ != 0 {
                    return unsupported("ASCLIN FLAGSSET.TWRQS wake request");
                }
                self.raise(value & FLAGS_ALL, ctx);
                self.kick(ctx);
            }
            FLAGSCLEAR => r.flags &= !value,
            FLAGSENABLE => r.enable = merge(r.enable, value, mask) & ENABLE_RW,
            TXDATA => self.write_data(value, ctx)?,
            CSR => {
                let new = merge(r.csr, value, mask) & 0x1F;
                if !matches!(new, 0 | 2 | 4) {
                    return unsupported("ASCLIN CSR.CLKSEL other than fASCLINF and fASCLINS");
                }
                r.csr = new;
                self.retime(ctx);
            }
            _ => return Err(Fault::Denied),
        }
        Ok(())
    }

    /// Applies a changed clock or divider to everything that runs.
    fn retime(&mut self, ctx: &mut Ctx) {
        self.settle_samples(ctx);
        let (now, rate) = (ctx.now(), self.ticks());
        self.st.free = None;
        if let Some(tx) = &mut self.st.tx {
            tx.time.change(now, rate);
            ctx.cancel(T_TX);
        }
        if let Some(rx) = &mut self.st.rx {
            rx.time.change(now, rate);
            ctx.cancel(T_RX);
            self.schedule_rx(ctx);
        }
        self.retime_lin(rate, ctx);
        self.input_changed(ctx);
        self.run_tx(ctx);
        self.kick(ctx);
    }

    /// Ends all activity, as a mode change does.
    fn stop(&mut self, ctx: &mut Ctx) {
        for token in [
            T_TX,
            T_RX,
            T_FILTER,
            T_COLLISION,
            T_BREAK,
            T_HEADER,
            T_RESPONSE,
        ] {
            ctx.cancel(token);
        }
        self.st.tx = None;
        self.st.rx = None;
        self.st.free = None;
        self.st.lin = Lin::default();
        self.set_tx(true, ctx);
        self.idle_pins(ctx);
        self.input_changed(ctx);
    }

    /// The kernel reset and every wider reset leave the same kernel state.
    fn reset_kernel(&mut self, ctx: &mut Ctx) {
        self.st.r = Registers::default();
        self.st.tx_fifo.clear();
        self.st.rx_fifo.clear();
        self.stop(ctx);
        self.st.r.flags = 0;
        self.update_rts(ctx);
        self.st.bpi.kernel_reset();
    }
}

impl Peripheral for Asclin {
    fn port(&self, name: &str) -> Option<Port> {
        let letter = |prefix: &str, first: Port, count: u8| {
            let [letter] = name.strip_prefix(prefix)?.as_bytes() else {
                return None;
            };
            let index = letter.checked_sub(b'A').filter(|i| *i < count)?;
            Some(Port(first.0 + u16::from(index)))
        };
        match name {
            "TX" => Some(PORT_TX),
            "SCLK" => Some(PORT_SCLK),
            "SLSO" => Some(PORT_SLSO),
            "RTS" => Some(PORT_RTS),
            _ => letter("RX", PORT_RXA, 8).or_else(|| letter("CTS", PORT_CTSA, 4)),
        }
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        match name {
            "TX" => Some(IRQ_TX),
            "RX" => Some(IRQ_RX),
            "ERR" => Some(IRQ_ERR),
            _ => None,
        }
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::AsclinFast, Clock::AsclinSlow]
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        self.reset_kernel(ctx);
        if kind != ResetKind::Module {
            self.st.bpi = Bpi::default();
        }
    }
    word_registers!();
    fn steady(&self, offset: u32, _width: Width) -> bool {
        offset & !3 != RXDATA
    }
    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        match token {
            T_TX => self.run_tx(ctx),
            T_RX => self.settle_samples(ctx),
            T_FILTER => self.set_line(self.raw_line(), ctx),
            T_COLLISION => self.check_collision(ctx),
            T_BREAK => self.check_break(ctx),
            T_HEADER => self.header_timeout(ctx),
            T_RESPONSE => self.response_timeout(ctx),
            _ => {}
        }
    }
    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        match clock {
            Clock::AsclinFast => self.st.fast = (ctx.now(), rate),
            Clock::AsclinSlow => self.st.slow = (ctx.now(), rate),
            _ => return,
        }
        self.retime(ctx);
    }
    fn input(&mut self, port: Port, level: Logic, ctx: &mut Ctx) {
        if let Some(i) = port.0.checked_sub(PORT_RXA.0).filter(|i| *i < 8) {
            // A floating receive line counts as idle.
            let bit = 1 << i;
            if level.known().unwrap_or(true) {
                self.st.rx_in |= bit;
            } else {
                self.st.rx_in &= !bit;
            }
            self.input_changed(ctx);
        } else if let Some(cts) = port
            .0
            .checked_sub(PORT_CTSA.0)
            .and_then(|i| self.st.cts_in.get_mut(usize::from(i)))
        {
            *cts = level;
            self.kick(ctx);
        }
    }
    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::{Modeled, Partial, Unsupported};
        let entry = |feature: &str, status, note: &str| Capability {
            feature: format!("ASCLIN {feature}"),
            status,
            note: note.into(),
        };
        vec![
            entry(
                "asynchronous mode",
                Modeled,
                "iLLD IfxAsclin_Asc. TC after each frame, a start after the next clock edge, and a \
                 faulty character in the FIFO are the author's knowledge: family manual not \
                 available locally",
            ),
            entry(
                "SPI master",
                Modeled,
                "iLLD IfxAsclin_Spi, TC37x data sheet figure 3-13. One slave select pulse per word, \
                 continuous without an idle delay, is an assumption",
            ),
            entry(
                "LIN master and slave",
                Partial,
                "iLLD IfxAsclin_Lin. LEAD as break delimiter, IDLE as space between bytes and timer \
                 start at the break are the author's knowledge. A timeout threshold of zero is off. \
                 No autobaud and no wake request",
            ),
            entry(
                "FIFO service requests",
                Partial,
                "Combined, single and batch move mode from the author's knowledge. No single stage \
                 receive buffer",
            ),
            entry(
                "RTS and CTS",
                Partial,
                "RTS is inactive above RXFIFOCON.INTLEVEL: an assumption, the threshold is not in a \
                 local source",
            ),
            entry(
                "glitch filter",
                Partial,
                "An edge passes after IOCR.DEPTH prescaled clocks of a stable level",
            ),
            entry(
                "collision detection",
                Partial,
                "A LIN transfer stops at a collision, an asynchronous one continues: an assumption",
            ),
            entry(
                "access protection",
                Partial,
                "ENDINIT and ACCEN0. Which registers need them is the author's knowledge",
            ),
            entry(
                "module identification, debug suspend",
                Unsupported,
                "The value of ID has no local source. OCS has no effect without a debugger",
            ),
        ]
    }
}
