//! The master: phases of a frame, and the clock and data of each word.

use super::*;
use crate::sampler::{Plan, Sampler};
use crate::wave::{Shift, line_order};

/// With the codes of STATUS.PHASE.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Phase {
    #[default]
    Wait = 0,
    IdleA = 1,
    IdleB = 2,
    Lead = 3,
    Data = 4,
    Trail = 5,
    Expect = 6,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Master {
    pub phase: Phase,
    /// The end of a phase other than wait and data.
    until: u64,
    /// The channel whose select output is active.
    selected: Option<u32>,
    word: Option<Word>,
    /// Bits of the block after the current word.
    left: u32,
    /// Parity of the data bits of the block, sent and received.
    sent_odd: bool,
    received_odd: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Word {
    shift: Shift,
    sampler: Sampler,
    data_bits: u8,
}

impl Master {
    /// Takes the samples up to now. The input had this level since the last call.
    pub(super) fn settle(&mut self, now: SimTime, level: bool) {
        if let Some(word) = &mut self.word {
            word.sampler.advance(now, level);
        }
    }
    pub(super) fn retime(&mut self, time: Timeline) {
        if let Some(word) = &mut self.word {
            word.sampler.time = time;
        }
    }
}

impl Qspi {
    pub(super) fn master_input(&self) -> bool {
        if self.globalcon(LB) {
            self.st.pins.level(PORT_MTSR)
        } else {
            self.input_level(PORT_MRSTA, field(self.st.r.pisel, 0, 3))
        }
    }
    /// Takes the samples that are due, before a level changes.
    pub(super) fn settle(&mut self, ctx: &mut Ctx) {
        let level = self.master_input();
        self.st.master.settle(ctx.now(), level);
    }

    /// Performs all steps that are due and schedules the next one.
    pub(super) fn run_master(&mut self, ctx: &mut Ctx) {
        if self.is_slave() {
            return;
        }
        loop {
            let next = match self.st.master.phase {
                Phase::Wait => {
                    self.load_configuration(ctx);
                    if !self.globalcon(EN) || !self.data_waits() {
                        return;
                    }
                    self.st.time.next(ctx.now())
                }
                Phase::Expect => {
                    if self.data_arrived(ctx) {
                        self.st.time.next(ctx.now())
                    } else {
                        self.st.master.until
                    }
                }
                Phase::Data => match &self.st.master.word {
                    Some(word) => word.shift.next(),
                    None => return,
                },
                _ => self.st.master.until,
            };
            match self.st.time.time(next) {
                Some(at) if at <= ctx.now() => {}
                Some(at) => return ctx.schedule(at, T_MASTER),
                None => return,
            }
            if !self.step(next, ctx) {
                return;
            }
        }
    }
    /// The expect phase can end.
    fn data_arrived(&mut self, ctx: &mut Ctx) -> bool {
        if self.st.master.left == 0 {
            self.load_configuration(ctx);
        }
        self.data_waits()
    }

    fn enter(&mut self, phase: Phase, until: u64) {
        self.st.master.phase = phase;
        self.st.master.until = until;
    }
    /// One transition of the state machine at tick `at`. Returns false to wait for data.
    fn step(&mut self, at: u64, ctx: &mut Ctx) -> bool {
        let bacon = self.bacon();
        match self.st.master.phase {
            Phase::Wait => {
                if let Some(what) = self.unusable(bacon) {
                    ctx.unsupported(what);
                    return false;
                }
                self.transition(Transition::EndOfWait, ctx);
                self.enter(Phase::IdleA, at + bacon.idle());
            }
            Phase::IdleA => {
                self.set_clock(false, ctx);
                self.enter(Phase::IdleB, at + bacon.idle());
            }
            Phase::IdleB => {
                self.st.master.selected = Some(bacon.channel());
                self.update_selects(ctx);
                self.transition(Transition::StartOfFrame, ctx);
                self.enter(Phase::Lead, at + bacon.lead());
            }
            Phase::Lead => {
                self.st.master.left = bacon.bits(self.st.r.xxlcon);
                self.st.master.sent_odd = false;
                self.st.master.received_odd = false;
                self.begin_word(at, ctx);
            }
            Phase::Data => self.step_word(at, ctx),
            Phase::Trail if bacon.last() => {
                self.st.master.selected = None;
                self.update_selects(ctx);
                self.enter(Phase::Wait, at);
                self.transition(Transition::EndOfFrame, ctx);
            }
            Phase::Trail => {
                if self.data_arrived(ctx) {
                    self.resume(at, ctx);
                } else {
                    self.expect(at, ctx);
                }
            }
            Phase::Expect if self.data_waits() => {
                self.transition(Transition::EndOfExpect, ctx);
                self.resume(at, ctx);
            }
            Phase::Expect => {
                self.raise(E_EXPECT, ctx);
                ctx.cancel(T_MASTER);
                // One report for each wait.
                self.st.master.until = u64::MAX;
                return false;
            }
        }
        true
    }

    fn unusable(&self, bacon: Bacon) -> Option<&'static str> {
        let (_, [_, b, c]) = self.econ(bacon.channel()).segments();
        (b + c == 0).then_some("QSPI ECON without the bit segments B and C")
    }

    /// Goes on within a frame, with the next word or the next block.
    fn resume(&mut self, at: u64, ctx: &mut Ctx) {
        if self.st.master.left > 0 {
            return self.begin_word(at, ctx);
        }
        let bacon = self.bacon();
        if self.st.master.selected != Some(bacon.channel()) {
            // The select of a running frame does not move to another channel.
            self.raise(E_CONFIG, ctx);
        }
        self.enter(Phase::Lead, at + bacon.lead());
    }
    fn expect(&mut self, at: u64, ctx: &mut Ctx) {
        self.transition(Transition::StartOfExpect, ctx);
        let timeout = 1 << (field(self.st.r.globalcon, 10, 4) + 6);
        self.enter(Phase::Expect, at.saturating_add(timeout));
    }

    fn begin_word(&mut self, at: u64, ctx: &mut Ctx) {
        let Some(data) = self.take_data(ctx) else {
            if let Some(Entry::Config(_)) = self.st.tx_fifo.front() {
                // A configuration where the block still needs data ends the block.
                self.st.master.left = 0;
                self.raise(E_CONFIG, ctx);
                return self.enter(Phase::Trail, at + self.bacon().trail());
            }
            return self.expect(at, ctx);
        };
        let bacon = self.bacon();
        let econ = self.econ(bacon.channel());
        let data_bits = self.st.master.left.min(32) as u8;
        self.st.master.left -= u32::from(data_bits);
        let mut line = line_order(u64::from(data), data_bits, bacon.msb_first());
        self.st.master.sent_odd ^= line.count_ones() & 1 != 0;
        let mut bits = data_bits;
        if econ.parity() && self.st.master.left == 0 {
            let parity = self.st.master.sent_odd != bacon.odd_parity();
            line |= u64::from(parity) << bits;
            bits += 1;
        }
        let (quantum, [a, b, c]) = econ.segments();
        let quantum = quantum * (u64::from(field(self.st.r.globalcon, 0, 8)) + 1);
        let period = quantum * (a + b + c);
        let plan = Plan {
            base: at,
            period,
            point: quantum * (a + b),
            bits,
            median: false,
        };
        let leading = econ.shift_on_leading();
        self.st.master.word = Some(Word {
            shift: Shift::new(at, period, quantum * a, line, bits, leading),
            sampler: Sampler::new(self.st.time, plan),
            data_bits,
        });
        self.enter(Phase::Data, at);
    }

    fn step_word(&mut self, at: u64, ctx: &mut Ctx) {
        // The samples up to now see the lines before this step.
        self.settle(ctx);
        let Some(word) = &mut self.st.master.word else {
            return;
        };
        let Some(edge) = word.shift.step() else {
            return self.end_word(at, ctx);
        };
        self.set_clock(edge.active, ctx);
        if let Some(level) = edge.data {
            self.st.pins.set(PORT_MTSR, level, ctx);
        }
    }
    fn end_word(&mut self, at: u64, ctx: &mut Ctx) {
        let Some(word) = self.st.master.word.take() else {
            return;
        };
        self.set_clock(false, ctx);
        let (bacon, bits) = (self.bacon(), word.data_bits);
        let line = word.sampler.bits();
        let data = line_order(line, bits, false);
        self.st.master.received_odd ^= data.count_ones() & 1 != 0;
        if word.sampler.plan.bits > bits {
            let parity = line >> bits & 1 != 0;
            if parity != (self.st.master.received_odd != bacon.odd_parity()) {
                self.raise(E_PARITY, ctx);
            }
        }
        self.deliver(line_order(data, bits, bacon.msb_first()) as u32, ctx);
        if self.st.master.left > 0 {
            self.begin_word(at, ctx);
        } else {
            self.enter(Phase::Trail, at + bacon.trail());
        }
    }

    fn set_clock(&mut self, active: bool, ctx: &mut Ctx) {
        let idle = self.econ(self.bacon().channel()).idle_high();
        self.st.pins.set(PORT_SCLK, active != idle, ctx);
    }
    /// Levels of all select outputs from SSOC: the active level and the enable of each.
    pub(super) fn update_selects(&mut self, ctx: &mut Ctx) {
        let (levels, enables) = (self.st.r.ssoc & 0xFFFF, self.st.r.ssoc >> 16);
        for channel in 0..16u16 {
            let active = self.st.master.selected == Some(channel.into());
            let active = active && enables >> channel & 1 != 0;
            let active_high = levels >> channel & 1 != 0;
            let port = Port(PORT_SLSO0.0 + channel);
            self.st.pins.set(port, active == active_high, ctx);
        }
    }
    pub(super) fn idle_pins(&mut self, ctx: &mut Ctx) {
        self.set_clock(false, ctx);
        self.st.pins.set(PORT_MTSR, false, ctx);
        self.st.pins.set(PORT_MRST, self.globalcon(STIP), ctx);
    }
}
