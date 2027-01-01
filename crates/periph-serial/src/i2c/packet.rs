//! Packets: the FIFO with its requests, and the bytes on the bus.

use super::*;

/// What the bus does for the packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Stage {
    /// Nothing is on the bus yet.
    New,
    /// The clock is low until the FIFO has a byte.
    WaitData,
    /// The clock is low until the FIFO has room.
    WaitRoom,
    /// The byte and the number of bits that are done.
    Send(u8, u8),
    /// The acknowledge of the device.
    Acknowledged,
    Receive(u8, u8),
    /// The acknowledge of the master.
    Acknowledge,
    Stop,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Packet {
    stage: Stage,
    /// Bytes that are not on the bus yet.
    send: u32,
    /// Bytes that the driver still has to write.
    unwritten: u32,
    /// Bytes that are still to come.
    receive: u32,
    /// The next byte is the first after a start condition.
    address: bool,
    read: bool,
    /// Bytes that were taken from the first word of the FIFO.
    taken: u32,
    /// Bytes of an unfinished received word.
    word: u32,
    filled: u32,
}

impl Packet {
    pub fn reads(&self) -> bool {
        self.read
    }
}

impl I2c {
    /// Number of words in a burst, and of bytes in a word.
    fn tx_shape(&self) -> (usize, u32) {
        let fifocfg = self.st.r.fifocfg;
        (1 << field(fifocfg, 4, 2), 4 >> field(fifocfg, 12, 2))
    }
    fn rx_shape(&self) -> (usize, u32) {
        let fifocfg = self.st.r.fifocfg;
        (1 << field(fifocfg, 0, 2), 4 >> field(fifocfg, 8, 2))
    }

    /// Asks the driver for words, or offers them.
    pub(super) fn request(&mut self, ctx: &mut Ctx) {
        if self.st.r.requests != 0 {
            return;
        }
        let (burst, bytes) = self.tx_shape();
        let packet = self.st.packet.as_ref();
        let wanted = packet.map_or(0, |p| p.unwritten.div_ceil(bytes)) as usize;
        let request = if wanted > 0 {
            one_request(DEPTH - self.st.tx_fifo.len(), wanted, burst)
        } else {
            let (burst, bytes) = self.rx_shape();
            let coming = packet.map_or(0, |p| {
                // A word is in the FIFO when it is full or the packet ends.
                (p.receive + p.filled).div_ceil(bytes)
            });
            let here = self.st.rx_fifo.len();
            one_request(here, here + coming as usize, burst)
        };
        self.st.r.requests = request;
        if request & self.st.r.imsc != 0 {
            ctx.service(IRQ_DTR);
        }
    }

    /// TPS was written.
    pub(super) fn begin_packet(&mut self, ctx: &mut Ctx) -> Result<(), Fault> {
        if !self.st.r.run || self.st.r.tps == 0 {
            return Ok(());
        }
        if self.st.packet.is_some() || self.st.bus.busy() {
            return unsupported("I2C TPSCTRL write while the bus is at work");
        }
        if self.st.r.fifocfg & (TXFC | RXFC) != TXFC | RXFC {
            return unsupported("I2C without FIFO flow control");
        }
        self.st.aborted = false;
        self.st.tx_fifo.clear();
        self.st.packet = Some(Packet {
            stage: Stage::New,
            send: self.st.r.tps,
            unwritten: self.st.r.tps,
            receive: 0,
            address: true,
            read: false,
            taken: 0,
            word: 0,
            filled: 0,
        });
        self.request(ctx);
        Ok(())
    }

    /// ENDDCTRL was written.
    pub(super) fn end_data(&mut self, value: u32, ctx: &mut Ctx) -> Result<(), Fault> {
        if value & SETRSC != 0 {
            return unsupported("I2C ENDDCTRL.SETRSC restart condition");
        }
        if value & SETEND != 0 && self.st.bus.owned {
            if self.st.packet.is_some() || self.st.bus.busy() {
                return unsupported("I2C ENDDCTRL.SETEND within a packet");
            }
            self.begin(Symbol::Stop, ctx);
        }
        Ok(())
    }

    pub(super) fn write_data(&mut self, word: u32, ctx: &mut Ctx) {
        let (_, bytes) = self.tx_shape();
        let full = self.st.tx_fifo.len() >= DEPTH;
        let Some(packet) = self.st.packet.as_mut().filter(|p| p.unwritten > 0 && !full) else {
            // The driver answers a request that the missing acknowledge has overtaken.
            if !self.st.aborted {
                self.raise_error(TXF_OFL, ctx);
            }
            return;
        };
        packet.unwritten = packet.unwritten.saturating_sub(bytes);
        self.st.tx_fifo.push_back(word);
        match packet.stage {
            Stage::New if self.st.bus.owned => self.begin(Symbol::Restart, ctx),
            Stage::New if !self.st.bus.busy() => self.begin(Symbol::Start, ctx),
            Stage::WaitData => self.send_byte(ctx),
            _ => {}
        }
    }
    pub(super) fn read_data(&mut self, ctx: &mut Ctx) -> u32 {
        let Some(word) = self.st.rx_fifo.pop_front() else {
            self.raise_error(RXF_UFL, ctx);
            return 0;
        };
        if self.stage() == Some(Stage::WaitRoom) {
            self.receive_byte(ctx);
        }
        word
    }

    fn stage(&self) -> Option<Stage> {
        self.st.packet.as_ref().map(|p| p.stage)
    }
    fn set_stage(&mut self, stage: Stage) {
        if let Some(packet) = &mut self.st.packet {
            packet.stage = stage;
        }
    }

    /// The next byte of the packet from the FIFO.
    fn take_byte(&mut self, ctx: &mut Ctx) -> Option<u8> {
        let (_, bytes) = self.tx_shape();
        let word = *self.st.tx_fifo.front()?;
        let packet = self.st.packet.as_mut()?;
        let byte = word >> (packet.taken * 32 / bytes);
        packet.taken += 1;
        packet.send = packet.send.saturating_sub(1);
        if packet.taken == bytes || packet.send == 0 {
            packet.taken = 0;
            self.st.tx_fifo.pop_front();
            self.request(ctx);
        }
        Some(byte as u8)
    }
    fn send_byte(&mut self, ctx: &mut Ctx) {
        let Some(byte) = self.take_byte(ctx) else {
            return self.set_stage(Stage::WaitData);
        };
        if let Some(packet) = self.st.packet.as_mut().filter(|p| p.address) {
            packet.read = byte & 1 != 0;
            if byte & 0xF8 == 0x08 {
                return ctx.unsupported("I2C high speed mode");
            }
        }
        self.set_stage(Stage::Send(byte, 0));
        self.begin(Symbol::Bit(byte & 0x80 != 0), ctx);
    }
    fn receive_byte(&mut self, ctx: &mut Ctx) {
        if self.st.rx_fifo.len() >= DEPTH {
            return self.set_stage(Stage::WaitRoom);
        }
        self.set_stage(Stage::Receive(0, 0));
        self.begin(Symbol::Bit(true), ctx);
    }
    /// Puts a received byte into its word.
    fn keep(&mut self, byte: u8, ctx: &mut Ctx) {
        let (_, bytes) = self.rx_shape();
        let Some(packet) = &mut self.st.packet else {
            return;
        };
        packet.word |= u32::from(byte) << (packet.filled * 32 / bytes);
        packet.filled += 1;
        packet.receive = packet.receive.saturating_sub(1);
        self.st.r.rps += 1;
        if packet.filled == bytes || packet.receive == 0 {
            self.st.rx_fifo.push_back(packet.word);
            packet.word = 0;
            packet.filled = 0;
            self.request(ctx);
        }
    }

    /// The bus has done what [`begin`](Self::begin) asked for.
    pub(super) fn turn_done(&mut self, symbol: Symbol, sampled: bool, ctx: &mut Ctx) {
        match symbol {
            Symbol::Start | Symbol::Restart => return self.send_byte(ctx),
            Symbol::Stop => {
                self.st.packet = None;
                return self.raise_protocol(TX_END, ctx);
            }
            Symbol::Bit(_) => {}
        }
        match self.stage() {
            Some(Stage::Send(byte, bits)) => {
                let level = |n: u8| byte.checked_shl(n.into()).unwrap_or(0) & 0x80 != 0;
                if level(bits) && !sampled {
                    return self.lose(ctx);
                }
                let bits = bits + 1;
                if bits < 8 {
                    self.set_stage(Stage::Send(byte, bits));
                    self.begin(Symbol::Bit(level(bits)), ctx);
                } else {
                    self.set_stage(Stage::Acknowledged);
                    self.begin(Symbol::Bit(true), ctx);
                }
            }
            Some(Stage::Acknowledged) if sampled => {
                self.abort();
                self.raise_protocol(NACK, ctx);
                self.finish(SONA, ctx);
            }
            Some(Stage::Acknowledged) => self.go_on(ctx),
            Some(Stage::Receive(byte, bits)) => {
                let byte = byte << 1 | u8::from(sampled);
                let bits = bits + 1;
                if bits < 8 {
                    self.set_stage(Stage::Receive(byte, bits));
                    return self.begin(Symbol::Bit(true), ctx);
                }
                self.keep(byte, ctx);
                self.set_stage(Stage::Acknowledge);
                let last = self.st.packet.as_ref().is_some_and(|p| p.receive == 0);
                self.begin(Symbol::Bit(last), ctx);
            }
            Some(Stage::Acknowledge) => {
                if self.st.packet.as_ref().is_some_and(|p| p.receive == 0) {
                    self.finish(SOPE, ctx);
                } else {
                    self.receive_byte(ctx);
                }
            }
            _ => {}
        }
    }

    /// The device has acknowledged a byte.
    fn go_on(&mut self, ctx: &mut Ctx) {
        let size = self.st.r.mrps;
        let Some(packet) = &mut self.st.packet else {
            return;
        };
        let address = std::mem::take(&mut packet.address);
        if address && packet.read {
            if size == 0 {
                return ctx.unsupported("I2C reception without a packet size in MRPSCTRL");
            }
            packet.receive = size;
            self.st.r.rps = 0;
            self.raise_protocol(RX, ctx);
            self.receive_byte(ctx);
        } else if packet.send > 0 {
            self.send_byte(ctx);
        } else {
            self.finish(SOPE, ctx);
        }
    }

    /// Ends a packet, with a stop condition if the bit `stop` of ADDRCFG asks for it. Otherwise the
    /// master keeps the bus and holds the clock low.
    fn finish(&mut self, stop: u32, ctx: &mut Ctx) {
        if self.st.r.addrcfg & stop != 0 {
            self.set_stage(Stage::Stop);
            self.begin(Symbol::Stop, ctx);
        } else {
            self.st.packet = None;
            self.raise_protocol(TX_END, ctx);
        }
    }
    /// What the driver has written or still wants to write has no use any more.
    fn abort(&mut self) {
        self.st.aborted = true;
        self.st.tx_fifo.clear();
        self.st.r.requests = 0;
        if let Some(packet) = &mut self.st.packet {
            packet.unwritten = 0;
        }
    }
    /// The data line is low although this master released it.
    pub(super) fn lose(&mut self, ctx: &mut Ctx) {
        self.abort();
        self.st.packet = None;
        self.st.bus = Bus::default();
        self.reschedule(ctx);
        self.st.pins.set(PORT_SCL, true, ctx);
        self.st.pins.set(PORT_SDA, true, ctx);
        self.raise_protocol(AL, ctx);
    }
}

/// The request for a packet of which `ready` words can move now and `all` in total.
fn one_request(ready: usize, all: usize, burst: usize) -> u32 {
    let (size, flags) = if all >= burst && burst > 1 {
        (burst, [BREQ, LBREQ])
    } else {
        (1, [SREQ, LSREQ])
    };
    let [more, last] = flags;
    match ready.min(all) {
        n if n < size => 0,
        _ if all == size => last,
        _ => more,
    }
}
