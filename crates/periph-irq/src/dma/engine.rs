//! The move engines: channel arbitration, bus accesses, and the end of transfers and transactions.
use super::channel::{Shadow, chcsr, tsr};
use super::{Dma, IRQ_ERROR, MOVE_CYCLES};
use crate::reg::Lanes;
use serde::{Deserialize, Serialize};
use sim_kernel::{SimTime, TickClock};
use sim_periph::{Ctx, Effect, IrqLine, Token};
use tricore_memory::{BusError, BusErrorKind, Width};

pub const ENGINES: usize = 2;

/// Error bits, at the same places in ERRSR and CLRE.
pub mod err {
    pub const SER: u32 = 1 << 16;
    pub const DER: u32 = 1 << 17;
    pub const SPBER: u32 = 1 << 20;
    pub const SRIER: u32 = 1 << 21;
    pub const SLLER: u32 = 1 << 25;
    pub const DLLER: u32 = 1 << 26;
    /// The bits that EER can enable. ELER covers both linked list errors here.
    pub const ENABLES: u32 = SER | DER | DLLER;
}

/// What an engine does now. The number counts the bus accesses of the step.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Step {
    #[default]
    Idle,
    /// Waits for the event that starts the next move.
    Wait,
    Read(u8),
    Write(u8),
    Stamp,
    Load(u8),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Engine {
    step: Step,
    /// The channel in work, or the last one.
    pub channel: u8,
    moves_left: u8,
    /// A wrap interrupt became due in this transfer.
    wrapped: bool,
    /// Identifies the outstanding bus access. An aborted access has an older number.
    access: u32,
    /// MEmR0 to MEmR7.
    pub data: [u32; 8],
    pub errsr: u32,
    pub eer: u32,
}

impl Engine {
    pub fn busy(&self) -> bool {
        self.step != Step::Idle
    }
    /// RS and WS of MEmSR.
    pub fn status(&self) -> u32 {
        let phase = match self.step {
            Step::Read(_) | Step::Load(_) => 1,
            Step::Write(_) | Step::Stamp => 1 << 4,
            Step::Idle | Step::Wait => 0,
        };
        phase | u32::from(self.channel) << 16
    }
}

fn beat_width(bytes: u32) -> Width {
    match bytes {
        1 => Width::Byte,
        2 => Width::Half,
        4 => Width::Word,
        _ => Width::Double,
    }
}

/// Which bus an address belongs to. Segment FH up to F7FF FFFFH is the SPB.
///
/// Reference: TC37x User's Manual Appendix V2.0.0, chapter 2, address maps
fn bus_error_bit(addr: u32) -> u32 {
    if (0xF000_0000..0xF800_0000).contains(&addr) {
        err::SPBER
    } else {
        err::SRIER
    }
}

impl Dma {
    /// A request by software, by the interrupt router or by a daisy chain.
    pub(super) fn request(&mut self, c: u8, ctx: &mut Ctx) {
        if self.st.requests & 1 << c != 0 {
            let ch = self.channel_mut(c);
            ch.tsr |= tsr::TRL;
            if ch.tsr & tsr::ETRL != 0 {
                let partition = ch.hrr;
                ctx.service(IrqLine(IRQ_ERROR + partition as u16));
            }
        } else {
            self.st.requests |= 1 << c;
            self.arbitrate(ctx);
        }
    }

    pub(super) fn hardware_request(&mut self, c: u8, ctx: &mut Ctx) {
        if self.channel(c).tsr & tsr::HTRE != 0 {
            self.request(c, ctx);
        }
    }

    /// Gives free engines to the requesting channels with the highest numbers.
    pub(super) fn arbitrate(&mut self, ctx: &mut Ctx) {
        while self.running() {
            let Some(e) = self.st.engines.iter().position(|e| !e.busy()) else {
                return;
            };
            let Some(c) = self.next_channel() else {
                return;
            };
            self.begin_transfer(e, c, ctx);
        }
    }

    fn next_channel(&self) -> Option<u8> {
        let mut open = self.st.requests;
        while open != 0 {
            let c = (127 - open.leading_zeros()) as u8;
            open &= !(1 << c);
            let ch = self.channel(c);
            let held = ch.tsr & tsr::HLTREQ != 0 || self.st.frozen && ch.susenr & 1 != 0;
            if !held && !self.in_engine(c) {
                return Some(c);
            }
        }
        None
    }

    pub(super) fn in_engine(&self, c: u8) -> bool {
        self.st.engines.iter().any(|e| e.busy() && e.channel == c)
    }

    fn begin_transfer(&mut self, e: usize, c: u8, ctx: &mut Ctx) {
        let ch = self.channel_mut(c);
        let missing = if ch.move_bytes().is_none() {
            Some("reserved channel data width")
        } else if ch.shadow() == Shadow::Unsupported {
            Some("double buffering, conditional linked list or reserved ADICR.SHCT")
        } else if ch.pattern_detection() {
            Some("pattern detection (CHCFGR.PATSEL)")
        } else {
            None
        };
        if let Some(what) = missing {
            self.st.requests &= !(1 << c);
            return ctx.unsupported(format!("DMA channel {c}: {what}"));
        }
        if ch.count() == 0 {
            ch.take_shadow();
            ch.set_count(ch.reload());
        }
        let moves_left = ch.moves();
        let engine = &mut self.st.engines[e];
        engine.channel = c;
        engine.moves_left = moves_left;
        engine.wrapped = false;
        self.wait(e, ctx);
    }

    fn wait(&mut self, e: usize, ctx: &mut Ctx) {
        self.st.engines[e].step = Step::Wait;
        if let (true, Some(rate)) = (self.running(), self.st.clock) {
            let at = TickClock::new(ctx.now(), rate)
                .edge(MOVE_CYCLES)
                .unwrap_or(SimTime::MAX);
            ctx.schedule(at, Token(e as u32));
        }
    }

    /// Stops or restarts the engines that wait for a move, after a change of the clock.
    pub(super) fn clock_gate(&mut self, was_running: bool, ctx: &mut Ctx) {
        let running = self.running();
        if running == was_running {
            return;
        }
        for e in 0..ENGINES {
            if self.st.engines[e].step == Step::Wait {
                if running {
                    self.wait(e, ctx);
                } else {
                    ctx.cancel(Token(e as u32));
                }
            }
        }
        self.arbitrate(ctx);
    }

    pub(super) fn start_move(&mut self, e: usize, ctx: &mut Ctx) {
        if self.st.engines.get(e).is_some_and(|x| x.step == Step::Wait) {
            self.issue(e, Step::Read(0), ctx);
        }
    }

    /// Takes a channel away from its engine.
    pub(super) fn abort(&mut self, c: u8, ctx: &mut Ctx) {
        for (i, e) in self.st.engines.iter_mut().enumerate() {
            if e.busy() && e.channel == c {
                if e.step == Step::Wait {
                    ctx.cancel(Token(i as u32));
                }
                e.step = Step::Idle;
            }
        }
    }

    fn move_bytes(&self, e: usize) -> u32 {
        let c = self.st.engines[e].channel;
        self.channel(c).move_bytes().unwrap_or(1)
    }

    /// Makes the bus access of a step.
    fn issue(&mut self, e: usize, step: Step, ctx: &mut Ctx) {
        let width = beat_width(self.move_bytes(e));
        let stamp = self.timestamp(ctx.now());
        let engine = &mut self.st.engines[e];
        engine.step = step;
        engine.access = engine.access.wrapping_add(1) & (u32::MAX >> 1);
        let id = engine.access << 1 | e as u32;
        let ch = &self.st.channels[usize::from(engine.channel)];
        let beat = |base: u32, n: u8| base.wrapping_add(8 * u32::from(n));
        ctx.push(match step {
            Step::Idle | Step::Wait => return,
            Step::Read(n) => Effect::BusRead {
                id,
                addr: beat(ch.sadr, n),
                width,
            },
            Step::Load(n) => Effect::BusRead {
                id,
                addr: beat(ch.shadr, n),
                width: Width::Double,
            },
            Step::Write(n) => {
                let at = 2 * usize::from(n);
                let pair = |i: usize| engine.data.get(i).copied().unwrap_or(0);
                Effect::BusWrite {
                    id,
                    addr: beat(ch.dadr, n),
                    width,
                    data: (u64::from(pair(at + 1)) << 32 | u64::from(pair(at))) & width.mask(),
                }
            }
            // The 32-bit time stamp follows the last move, at the next word address.
            Step::Stamp => Effect::BusWrite {
                id,
                addr: ch.dadr.wrapping_add(3) & !3,
                width: Width::Word,
                data: stamp.into(),
            },
        });
    }

    /// The result of the access that `issue` made.
    pub(super) fn complete(&mut self, id: u32, result: Result<u64, BusError>, ctx: &mut Ctx) {
        let e = (id & 1) as usize;
        let engine = &mut self.st.engines[e];
        if engine.access != id >> 1 {
            return;
        }
        let step = engine.step;
        if let Err(BusError {
            kind: BusErrorKind::Unsupported { what },
            ..
        }) = &result
        {
            return ctx.unsupported(format!("DMA channel {}: {what}", engine.channel));
        }
        if let (Step::Read(n) | Step::Load(n), Ok(value)) = (step, &result) {
            let at = 2 * usize::from(n);
            for (word, half) in engine.data.iter_mut().skip(at).zip([*value, value >> 32]) {
                *word = half as u32;
            }
        }
        let c = usize::from(engine.channel);
        let (sadr, dadr, shadr) = {
            let ch = &self.st.channels[c];
            (ch.sadr, ch.dadr, ch.shadr)
        };
        let last = (self.move_bytes(e) / 8).saturating_sub(1) as u8;
        match (step, result.is_ok()) {
            (Step::Idle | Step::Wait, _) => {}
            (Step::Read(n), true) if n < last => self.issue(e, Step::Read(n + 1), ctx),
            (Step::Read(_), true) => self.issue(e, Step::Write(0), ctx),
            (Step::Read(_), false) => {
                self.error(e, err::SER | bus_error_bit(sadr), ctx);
                self.finish_move(e, false, ctx);
            }
            (Step::Write(n), true) if n < last => self.issue(e, Step::Write(n + 1), ctx),
            (Step::Write(_), ok) => {
                if !ok {
                    self.error(e, err::DER | bus_error_bit(dadr), ctx);
                }
                self.finish_move(e, true, ctx);
            }
            (Step::Stamp, ok) => {
                if !ok {
                    self.error(e, err::DER | bus_error_bit(dadr), ctx);
                }
                self.finish_transfer(e, ctx);
            }
            (Step::Load(n), true) if n < 3 => self.issue(e, Step::Load(n + 1), ctx),
            (Step::Load(_), true) => self.install(e, ctx),
            (Step::Load(_), false) => {
                self.error(e, err::DLLER | bus_error_bit(shadr), ctx);
                self.release(e, ctx);
            }
        }
    }

    fn error(&mut self, e: usize, bits: u32, ctx: &mut Ctx) {
        let engine = &mut self.st.engines[e];
        engine.errsr = engine.errsr & !0x7F | bits | u32::from(engine.channel);
        let cause = if bits & err::SLLER != 0 {
            err::DLLER
        } else {
            bits
        };
        if engine.eer & cause & err::ENABLES != 0 {
            let partition = self.st.channels[usize::from(engine.channel)].hrr;
            ctx.service(IrqLine(IRQ_ERROR + partition as u16));
        }
    }

    fn finish_move(&mut self, e: usize, read: bool, ctx: &mut Ctx) {
        let bytes = self.move_bytes(e);
        let engine = &mut self.st.engines[e];
        let ch = &mut self.st.channels[usize::from(engine.channel)];
        let data: Vec<u8> = engine.data.iter().flat_map(|w| w.to_le_bytes()).collect();
        ch.checksum(data.get(..bytes as usize).filter(|_| read));
        engine.wrapped |= ch.advance(bytes);
        engine.moves_left = engine.moves_left.saturating_sub(1);
        if engine.moves_left != 0 {
            self.wait(e, ctx);
        } else if ch.stamp() && ch.count() == 1 {
            self.issue(e, Step::Stamp, ctx);
        } else {
            self.finish_transfer(e, ctx);
        }
    }

    fn finish_transfer(&mut self, e: usize, ctx: &mut Ctx) {
        let engine = &self.st.engines[e];
        let (c, wrapped) = (engine.channel, engine.wrapped);
        let ch = self.channel_mut(c);
        let counted = ch.count_down();
        let done = ch.count() == 0;
        if done && !ch.continuous() {
            ch.tsr &= !tsr::HTRE;
        }
        let keep_request = ch.whole_transaction() && !done;
        let list = done && ch.shadow().is_list();
        if counted || wrapped {
            ctx.service(IrqLine(c.into()));
        }
        if !keep_request {
            self.st.requests &= !(1 << c);
        }
        if done
            && let Some(next) = c.checked_sub(1)
            && self.channel(next).daisy_chained()
        {
            self.hardware_request(next, ctx);
        }
        if list {
            self.load_list(e, ctx);
        } else {
            self.release(e, ctx);
        }
    }

    fn load_list(&mut self, e: usize, ctx: &mut Ctx) {
        let c = self.st.engines[e].channel;
        let at = self.channel(c).shadr;
        if at.is_multiple_of(32) {
            self.issue(e, Step::Load(0), ctx);
        } else {
            ctx.unsupported(format!(
                "DMA channel {c}: linked list address {at:08X} is not aligned to 256 bits"
            ));
            self.release(e, ctx);
        }
    }

    /// Installs the control set that `Step::Load` read.
    fn install(&mut self, e: usize, ctx: &mut Ctx) {
        let engine = &self.st.engines[e];
        let c = engine.channel;
        let [rdcrc, sdcrc, sadr, dadr, adicr, chcfgr, shadr, control] = engine.data;
        let ch = self.channel_mut(c);
        let kind = ch.shadow();
        if kind == Shadow::SafeLinkedList && ch.sdcrc != sdcrc {
            self.error(e, err::SLLER, ctx);
            return self.release(e, ctx);
        }
        if kind != Shadow::AccumulatedLinkedList {
            (ch.rdcrc, ch.sdcrc) = (rdcrc, sdcrc);
        }
        (ch.sadr, ch.dadr, ch.shadr) = (sadr, dadr, shadr);
        ch.adicr = adicr & super::channel::ADICR_BITS;
        ch.chcfgr = chcfgr & super::channel::CHCFGR_BITS;
        // The engine is free before SCH of the new set asks for one.
        self.release(e, ctx);
        self.control(c, Lanes::word(control), ctx);
    }

    fn release(&mut self, e: usize, ctx: &mut Ctx) {
        let engine = &mut self.st.engines[e];
        engine.step = Step::Idle;
        let c = engine.channel;
        let ch = self.channel_mut(c);
        if ch.tsr & tsr::HLTREQ != 0 {
            ch.tsr |= tsr::HLTACK;
        }
        self.arbitrate(ctx);
    }

    /// The command bits of CHCSR, written by software or loaded with a linked list.
    pub(super) fn control(&mut self, c: u8, w: Lanes, ctx: &mut Ctx) {
        if w.strobe(chcsr::SWB) {
            ctx.unsupported(format!("DMA channel {c}: switch of double buffers"));
        }
        let ch = self.channel_mut(c);
        if w.strobe(chcsr::CWRP) {
            ch.chcsr &= !(chcsr::WRPS | chcsr::WRPD);
        }
        if w.strobe(chcsr::CICH) {
            ch.chcsr &= !(chcsr::ICH | chcsr::IPM);
        }
        if w.strobe(chcsr::SIT) {
            ctx.service(IrqLine(c.into()));
        }
        if w.strobe(chcsr::SCH) {
            self.request(c, ctx);
        }
    }
}
