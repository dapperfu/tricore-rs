//! The register map of the DMA and the effect of software accesses.
//!
//! Reference: TC37x User's Manual Appendix V2.0.0, table 220 (offsets and access modes)
use super::channel::{ADICR_BITS, CHCFGR_BITS, Shadow, tsr};
use super::engine::{ENGINES, err};
use super::{Dma, IRQ_ERROR, PARTITIONS};
use crate::reg::{Fault, Guard, Lanes};
use sim_kernel::SimTime;
use sim_periph::{Ctx, IrqLine};

const DISR: u32 = 1;
const DISS: u32 = 1 << 1;
const EDIS: u32 = 1 << 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reg {
    Clc,
    Id,
    Accen0(usize),
    Accen1,
    /// A register of a move engine, by its offset in the address range of the engine.
    Engine(usize, u32),
    TriggerSet,
    Pattern(usize),
    Time,
    Mode(usize),
    ErrorInterrupt(usize),
    Partition(u8),
    SuspendEnable(u8),
    SuspendAcknowledge(u8),
    State(u8),
    /// A word of the transaction control set.
    Control(u8, u32),
}

/// Base offset of an array with one register for each channel, and its variant.
type PerChannel = (u32, fn(u8) -> Reg);

impl Reg {
    pub fn decode(offset: u32, channels: u8) -> Option<Self> {
        let word = offset & !3;
        let array = |base: u32, count: u32| {
            let i = word.wrapping_sub(base) / 4;
            (word >= base && i < count).then_some(i)
        };
        let n = u32::from(channels);
        let partitions = PARTITIONS as u32;
        let per_channel: [PerChannel; 4] = [
            (0x1800, Reg::Partition),
            (0x1A00, Reg::SuspendEnable),
            (0x1C00, Reg::SuspendAcknowledge),
            (0x1E00, Reg::State),
        ];
        for (base, reg) in per_channel {
            if let Some(c) = array(base, n) {
                return Some(reg(c as u8));
            }
        }
        if let Some(i) = array(0x2000, 8 * n) {
            return Some(Reg::Control((i / 8) as u8, i % 8));
        }
        if let Some(i) = array(0x40, 2 * partitions) {
            return Some(match i % 2 {
                0 => Reg::Accen0((i / 2) as usize),
                _ => Reg::Accen1,
            });
        }
        if let Some(r) = array(0x1300, partitions) {
            return Some(Reg::Mode(r as usize));
        }
        if let Some(r) = array(0x1320, partitions) {
            return Some(Reg::ErrorInterrupt(r as usize));
        }
        match word {
            0 => Some(Reg::Clc),
            0x08 => Some(Reg::Id),
            0x1200 => Some(Reg::TriggerSet),
            0x1208 | 0x120C => Some(Reg::Pattern((word as usize - 0x1208) / 4)),
            0x1210 => Some(Reg::Time),
            _ => {
                let (engine, at) = ((word >> 12) as usize, word & 0xFFF);
                let exists = matches!(at, 0x120..=0x128 | 0x130 | 0x140..=0x15C | 0x180..=0x19C);
                (engine < ENGINES && exists).then_some(Reg::Engine(engine, at))
            }
        }
    }

    fn guard(self) -> Guard {
        match self {
            Reg::Clc | Reg::SuspendEnable(_) => Guard::Endinit,
            Reg::Accen0(_) | Reg::Mode(_) | Reg::Partition(_) => Guard::Safety,
            Reg::Id | Reg::Time | Reg::SuspendAcknowledge(_) => Guard::ReadOnly,
            Reg::Engine(_, at) if at != 0x120 && at != 0x128 => Guard::ReadOnly,
            _ => Guard::Supervisor,
        }
    }
}

const NO_ID: Fault = Fault::Unsupported("DMA_ID: value not in a local source");
const NO_OTSS: Fault = Fault::Unsupported("DMA_OTSS on-chip trigger set");

impl Dma {
    pub(super) fn value(&self, reg: Reg, now: SimTime) -> Result<u32, Fault> {
        Ok(match reg {
            Reg::Clc => self.st.clc | (self.st.clc & DISR) << 1,
            Reg::Id => return Err(NO_ID),
            Reg::TriggerSet => return Err(NO_OTSS),
            Reg::Accen0(r) => self.st.accen[r],
            Reg::Accen1 | Reg::ErrorInterrupt(_) => 0,
            Reg::Pattern(i) => self.st.patterns[i],
            Reg::Time => self.timestamp(now),
            Reg::Mode(r) => self.st.mode[r],
            Reg::Partition(c) => self.channel(c).hrr,
            Reg::SuspendEnable(c) => self.channel(c).susenr,
            Reg::SuspendAcknowledge(c) => {
                let held = self.st.frozen && self.channel(c).susenr & 1 != 0;
                u32::from(held && !self.in_engine(c))
            }
            Reg::State(c) => {
                let request = self.st.requests >> c & 1 != 0;
                self.channel(c).tsr | if request { tsr::CH } else { 0 }
            }
            Reg::Control(c, word) => self.channel(c).words()[word as usize],
            Reg::Engine(e, at) => {
                let engine = &self.st.engines[e];
                match at {
                    0x120 => engine.eer,
                    0x124 => engine.errsr,
                    0x128 => 0,
                    0x130 => engine.status(),
                    0x140..=0x15C => engine.data[(at as usize - 0x140) / 4],
                    _ => self.channel(engine.channel).words()[(at as usize - 0x180) / 4],
                }
            }
        })
    }

    pub(super) fn store(&mut self, reg: Reg, w: Lanes, ctx: &mut Ctx) -> Result<(), Fault> {
        if reg == Reg::Accen1 {
            // nBE: no implemented bits and no bus error.
            return Ok(());
        }
        reg.guard().check(ctx)?;
        match reg {
            Reg::Clc => {
                let was_running = self.running();
                self.st.clc = w.merge(self.st.clc, DISR | EDIS) & !DISS;
                self.clock_gate(was_running, ctx);
            }
            Reg::TriggerSet => return Err(NO_OTSS),
            Reg::Accen0(r) => self.st.accen[r] = w.merge(self.st.accen[r], u32::MAX),
            Reg::Pattern(i) => self.st.patterns[i] = w.merge(self.st.patterns[i], u32::MAX),
            Reg::Mode(r) => self.st.mode[r] = w.merge(self.st.mode[r], 1),
            Reg::ErrorInterrupt(r) => {
                if w.strobe(1) {
                    ctx.service(IrqLine(IRQ_ERROR + r as u16));
                }
            }
            Reg::Partition(c) => {
                let ch = self.channel_mut(c);
                ch.hrr = w.merge(ch.hrr, PARTITIONS as u32 - 1);
            }
            Reg::SuspendEnable(c) => {
                let ch = self.channel_mut(c);
                ch.susenr = w.merge(ch.susenr, 1);
                self.arbitrate(ctx);
            }
            Reg::State(c) => self.write_state(c, w, ctx),
            Reg::Control(c, word) => self.write_control(c, word, w, ctx),
            Reg::Engine(e, at) => {
                let engine = &mut self.st.engines[e];
                if at == 0x120 {
                    engine.eer = w.merge(engine.eer, err::ENABLES);
                } else {
                    engine.errsr &= !(w.data & w.mask & 0xFFFF_0000);
                }
            }
            Reg::Id | Reg::Time | Reg::SuspendAcknowledge(_) | Reg::Accen1 => {}
        }
        Ok(())
    }

    fn write_state(&mut self, c: u8, w: Lanes, ctx: &mut Ctx) {
        if w.strobe(tsr::RST) {
            self.abort(c, ctx);
            self.st.requests &= !(1 << c);
            let ch = self.channel_mut(c);
            ch.tsr &= tsr::ETRL;
            ch.chcsr = 0;
        }
        let in_engine = self.in_engine(c);
        let ch = self.channel_mut(c);
        ch.tsr = w.merge(ch.tsr, tsr::ETRL);
        match (w.strobe(tsr::ECH), w.strobe(tsr::DCH)) {
            (true, false) => ch.tsr |= tsr::HTRE,
            (false, true) => ch.tsr &= !tsr::HTRE,
            (true, true) => ctx.unsupported(format!("DMA channel {c}: TSR.ECH with TSR.DCH")),
            (false, false) => {}
        }
        if w.strobe(tsr::CTL) {
            ch.tsr &= !tsr::TRL;
        }
        if w.strobe(tsr::HLTCLR) {
            ch.tsr &= !(tsr::HLTREQ | tsr::HLTACK);
        } else if w.strobe(tsr::HLTREQ) {
            ch.tsr |= tsr::HLTREQ;
            if !in_engine {
                ch.tsr |= tsr::HLTACK;
            }
        }
        self.arbitrate(ctx);
    }

    fn write_control(&mut self, c: u8, word: u32, w: Lanes, ctx: &mut Ctx) {
        let active = self.st.requests >> c & 1 != 0 || self.in_engine(c);
        let ch = self.channel_mut(c);
        // An address for the running transaction waits in SHADR for the next one.
        let buffered = active || ch.count() != 0;
        let shadow = ch.shadow();
        let target = match word {
            0 => &mut ch.rdcrc,
            1 => &mut ch.sdcrc,
            2 if buffered && matches!(shadow, Shadow::Source { .. }) => &mut ch.shadr,
            2 => &mut ch.sadr,
            3 if buffered && matches!(shadow, Shadow::Destination { .. }) => &mut ch.shadr,
            3 => &mut ch.dadr,
            4 => &mut ch.adicr,
            5 => &mut ch.chcfgr,
            6 => match shadow {
                Shadow::Source { direct: false } | Shadow::Destination { direct: false } => return,
                _ => &mut ch.shadr,
            },
            _ => return self.control(c, w, ctx),
        };
        let writable = match word {
            4 => ADICR_BITS,
            5 => CHCFGR_BITS,
            _ => u32::MAX,
        };
        *target = w.merge(*target, writable);
    }
}
