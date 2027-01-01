//! The timer input modules in the GTM: input selection, registers and interrupts.
use super::cmu::{read_enables, write_enables};
use super::config::TIM_CHANNELS;
use super::irq::{Irq, IrqReg};
use super::tim::{FLAGS, Tim, View};
use super::{FIRST_TIM_LINE, Gtm, State, protected};
use crate::clock::NEVER;
use crate::regs::{Fault, bit, field};
use serde::{Deserialize, Serialize};
use sim_periph::{Ctx, IrqLine};

const CHANNEL: u32 = 0x80;
const INP_VAL: u32 = 0x74;
const IN_SRC: u32 = 0x78;
const RST: u32 = 0x7C;
/// TIMi_CHx_CTRL.CICTRL
const CICTRL: u32 = 6;

/// One TIM with its input selection.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TimModule {
    channels: [TimSlot; TIM_CHANNELS],
    /// TIMnINSEL
    pub select: u32,
    /// TIMi_IN_SRC: VAL_x in bit 2x and MODE_x in bit 2x + 1.
    source: u16,
    /// TIMi_AUX_IN_SRC
    pub aux: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct TimSlot {
    channel: Tim,
    irq: Irq,
    next: u64,
}

impl Default for TimSlot {
    fn default() -> Self {
        TimSlot {
            channel: Tim::default(),
            irq: Irq::default(),
            next: NEVER,
        }
    }
}

impl TimModule {
    fn inputs(&self, pins: u32) -> u32 {
        let levels = |pick: fn((bool, bool)) -> bool| -> u32 {
            self.channels
                .iter()
                .zip(0..)
                .map(|(s, k)| u32::from(pick(s.channel.filter_levels())) << k)
                .sum()
        };
        levels(|(_, out)| out) | levels(|(raw, _)| raw) << 8 | pins << 16
    }
    pub fn next(&self) -> u64 {
        self.channels.iter().map(|s| s.next).min().unwrap_or(NEVER)
    }
    /// The pending flags of the eight channels for the interrupt concentrator.
    pub fn pending(&self) -> u32 {
        self.channels
            .iter()
            .zip(0..)
            .map(|(s, k)| u32::from(s.irq.pending()) << k)
            .sum()
    }
    /// Whether an input follows an output channel.
    fn uses_outputs(&self) -> bool {
        (0..TIM_CHANNELS).any(|k| self.source >> (2 * k) & 3 == 1)
    }
}

impl State {
    fn view(&self) -> View<'_> {
        View {
            now: self.now,
            cmu: &self.cmu,
            tbu: &self.tbu,
            divider: self.cluster(0),
        }
    }
    /// Counts all TIM channels up to now, before the clocks change.
    pub(super) fn sync_tims(&mut self) {
        self.each_tim(Tim::sync);
    }
    pub(super) fn restart_tims(&mut self) {
        self.each_tim(Tim::restart);
    }
    fn each_tim(&mut self, change: fn(&mut Tim, View)) {
        let mut tims = std::mem::take(&mut self.tims);
        for slot in tims.iter_mut().flat_map(|m| &mut m.channels) {
            change(&mut slot.channel, self.view());
            slot.next = slot.channel.next(self.view());
        }
        self.tims = tims;
    }
}

impl Gtm {
    /// The input that a TIM channel selects.
    fn selected_input(&self, tim: usize, k: usize) -> Option<usize> {
        let select = self.state.tims.get(tim)?.select;
        let mux = self.connections.tin.get(tim * TIM_CHANNELS + k)?;
        mux.select(field(select, 4 * k as u32, 4))
            .flatten()
            .map(usize::from)
    }
    /// Purpose: Find the TIMs that a change of an input can reach.
    /// Requirements: None
    /// Plans: 31@plans/20270101_154421_faster-gtm.md
    pub(super) fn index_followers(&mut self) {
        let mut followers = vec![0; self.state.inputs.len()];
        for tim in 0..self.state.tims.len() {
            for input in (0..TIM_CHANNELS).filter_map(|k| self.selected_input(tim, k)) {
                if let Some(tims) = followers.get_mut(input) {
                    *tims |= 1 << tim;
                }
            }
        }
        self.followers = followers;
    }
    /// TIM_IN of all channels of a TIM, from TIMnINSEL.
    fn tim_pins(&self, tim: usize) -> u32 {
        (0..TIM_CHANNELS)
            .map(|k| {
                let input = self.selected_input(tim, k);
                let level = input.and_then(|n| self.state.inputs.get(n));
                u32::from(level.copied().unwrap_or(false)) << k
            })
            .sum()
    }
    /// AUX_IN: an output of the TOM or ATOM with the same number as the TIM.
    fn aux_input(&self, tim: usize, k: usize) -> bool {
        let aux = self.state.tims.get(tim).map_or(0, |m| m.aux);
        let second = bit(aux, 16 + k as u32);
        let channel = if second { (k + 1) % TIM_CHANNELS } else { k };
        self.config
            .output_channel(bit(aux, k as u32), tim, channel)
            .and_then(|n| self.state.levels.get(n))
            .is_some_and(|l| l[usize::from(second)])
    }
    /// F_IN: the signal before the filter.
    fn tim_input(&self, tim: usize, k: usize, pins: u32) -> bool {
        let Some(module) = self.state.tims.get(tim) else {
            return false;
        };
        let value = module.source >> (2 * k) & 1 != 0;
        if module.source >> (2 * k + 1) & 1 != 0 {
            return value;
        }
        if value {
            return self.aux_input(tim, k);
        }
        let previous = bit(module.channels[k].channel.ctrl(), CICTRL);
        let from = if previous {
            (k + TIM_CHANNELS - 1) % TIM_CHANNELS
        } else {
            k
        };
        pins >> from & 1 != 0
    }

    /// Brings the inputs of one TIM up to date.
    fn refresh_tim(&mut self, tim: usize, ctx: &mut Ctx) {
        let pins = self.tim_pins(tim);
        for k in 0..TIM_CHANNELS {
            let level = self.tim_input(tim, k, pins);
            let same = |m: &TimModule| m.channels[k].channel.filter_levels().0 == level;
            if !self.state.tims.get(tim).is_none_or(same) {
                self.with_tim(tim, k, pins, ctx, |t, view, pending, inputs| {
                    t.input(level, view, pending, inputs)
                });
            }
        }
    }
    pub(super) fn refresh_tims(&mut self, ctx: &mut Ctx) {
        // Without a clock the input synchronizers stand.
        if self.state.kernel.clocked() {
            for tim in 0..self.state.tims.len() {
                self.refresh_tim(tim, ctx);
            }
        }
    }
    /// The same after the change of one input. The other TIMs do not see it.
    pub(super) fn refresh_followers(&mut self, input: usize, ctx: &mut Ctx) {
        if !self.state.kernel.clocked() {
            return;
        }
        let mut tims = self.followers.get(input).copied().unwrap_or(0);
        while tims != 0 {
            self.refresh_tim(tims.trailing_zeros() as usize, ctx);
            tims &= tims - 1;
        }
        debug_assert!((0..self.state.tims.len()).all(|tim| self.follows(tim)));
    }
    /// Whether all channels of a TIM have taken their inputs.
    fn follows(&self, tim: usize) -> bool {
        let pins = self.tim_pins(tim);
        let channels = self.state.tims[tim].channels.iter().enumerate();
        channels
            .into_iter()
            .all(|(k, s)| s.channel.filter_levels().0 == self.tim_input(tim, k, pins))
    }
    /// The same after an output change, which only matters for inputs on AUX_IN.
    pub(super) fn refresh_aux(&mut self, ctx: &mut Ctx) {
        for tim in 0..self.state.tims.len() {
            if self.state.tims[tim].uses_outputs() {
                self.refresh_tim(tim, ctx);
            }
        }
    }
    /// Runs one step of a channel and reports its new flags.
    fn with_tim(
        &mut self,
        tim: usize,
        k: usize,
        pins: u32,
        ctx: &mut Ctx,
        step: impl FnOnce(&mut Tim, View, u32, u32) -> u8,
    ) {
        let s = &self.state;
        let Some(module) = s.tims.get(tim) else {
            return;
        };
        let inputs = module.inputs(pins);
        let mut slot = module.channels[k].clone();
        let pending = slot.irq.read(IrqReg::Notify);
        let flags = step(&mut slot.channel, s.view(), pending, inputs);
        let old = std::mem::replace(&mut slot.next, slot.channel.next(s.view()));
        self.due = match self.due {
            Some(due) if slot.next <= due => Some(slot.next),
            Some(due) if old > due => Some(due),
            _ => None,
        };
        let before = slot.irq.level();
        let pulse = flags != 0 && slot.irq.raise(flags);
        if pulse || (slot.irq.level() && !before) {
            ctx.service(tim_line(tim, k));
        }
        self.state.tims[tim].channels[k] = slot;
    }
    /// Does what is due in the TIM channels at the current tick.
    pub(super) fn fire_tims(&mut self, ctx: &mut Ctx) {
        for tim in 0..self.state.tims.len() {
            if self.state.tims[tim].next() > self.state.now {
                continue;
            }
            let pins = self.tim_pins(tim);
            for k in 0..TIM_CHANNELS {
                if self.state.tims[tim].channels[k].next <= self.state.now {
                    self.with_tim(tim, k, pins, ctx, Tim::fire);
                }
            }
        }
    }

    /// `offset` counts from the start of the TIM.
    pub(super) fn load_tim(&self, tim: usize, offset: u32) -> Result<u32, Fault> {
        let module = self.state.tims.get(tim).ok_or(Fault::Denied)?;
        match offset {
            INP_VAL => return Ok(module.inputs(self.tim_pins(tim))),
            IN_SRC => return Ok(read_enables(u32::from(module.source), 16)),
            RST => return Ok(0),
            _ => {}
        }
        let slot = module
            .channels
            .get((offset / CHANNEL) as usize)
            .ok_or(Fault::Denied)?;
        let reg = offset % CHANNEL;
        match irq_reg(reg) {
            Some(reg) => Ok(slot.irq.read(reg)),
            None if reg == ERROR_ENABLE => Ok(0),
            None => slot.channel.read(reg, self.state.view()),
        }
    }
    pub(super) fn store_tim(
        &mut self,
        tim: usize,
        offset: u32,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), Fault> {
        let open = !protected(self.state.ctrl);
        let module = self.state.tims.get_mut(tim).ok_or(Fault::Denied)?;
        match offset {
            INP_VAL => return Err(Fault::Denied),
            IN_SRC => module.source = write_enables(u32::from(module.source), data, 16) as u16,
            RST => {
                for (slot, k) in module.channels.iter_mut().zip(0..) {
                    if bit(data, k) {
                        *slot = TimSlot::default();
                    }
                }
            }
            _ => {
                let k = (offset / CHANNEL) as usize;
                let slot = module.channels.get_mut(k).ok_or(Fault::Denied)?;
                let reg = offset % CHANNEL;
                if let Some(reg) = irq_reg(reg) {
                    let before = slot.irq.level();
                    let pulse = slot.irq.write(reg, data, FLAGS, open);
                    if pulse || (slot.irq.level() && !before) {
                        ctx.service(tim_line(tim, k));
                    }
                    return Ok(());
                }
                if reg == ERROR_ENABLE {
                    return match data {
                        0 => Ok(()),
                        _ => Err(Fault::Unsupported("TIM error interrupt")),
                    };
                }
                let mut slot = slot.clone();
                slot.channel.write(reg, data, self.state.view())?;
                slot.next = slot.channel.next(self.state.view());
                self.state.tims[tim].channels[k] = slot;
            }
        }
        self.refresh_tim(tim, ctx);
        Ok(())
    }
    pub(super) fn store_tim_select(&mut self, tim: usize, value: u32, ctx: &mut Ctx) {
        if let Some(module) = self.state.tims.get_mut(tim) {
            module.select = value;
            self.index_followers();
            self.refresh_tim(tim, ctx);
        }
    }
    pub(super) fn store_tim_aux(
        &mut self,
        tim: usize,
        value: u32,
        ctx: &mut Ctx,
    ) -> Result<(), Fault> {
        self.state.tims.get_mut(tim).ok_or(Fault::Denied)?.aux = value & 0xFF_00FF;
        self.refresh_tim(tim, ctx);
        Ok(())
    }
}

/// TIMi_CHx_EIRQ_EN
const ERROR_ENABLE: u32 = 0x3C;

fn irq_reg(reg: u32) -> Option<IrqReg> {
    Some(match reg {
        0x2C => IrqReg::Notify,
        0x30 => IrqReg::Enable,
        0x34 => IrqReg::Force,
        0x38 => IrqReg::Mode,
        _ => return None,
    })
}
fn tim_line(tim: usize, k: usize) -> IrqLine {
    IrqLine(FIRST_TIM_LINE + (tim * TIM_CHANNELS + k) as u16)
}
