//! The register map of the GTM.
use super::cmu::read_enables;
use super::group::GroupReg;
use super::irq::IrqReg;
use super::output::Outcome;
use super::{ADC_TRIGGERS_PER_UNIT, Gtm, config, protected};
use crate::kernel::{KernelAction, KernelReg};
use crate::regs::{Fault, Lanes, bit, extract, field};
use sim_periph::Ctx;
use tricore_memory::Width;

const CMU: u32 = 0x300;
const TBU: u32 = 0x100;
const TIM: u32 = 0x1000;
const TOM: u32 = 0x8000;
const ATOM: u32 = 0xE_8000;
const MODULE: u32 = 0x800;
const CDTM: u32 = 0xE_4000;
const CCM: u32 = 0xE_2000;
/// From here on are the registers of the AURIX bus interface. They allow all access widths.
const WRAPPER: u32 = 0x9_FD00;
const WRAPPER_END: u32 = 0xA_0000;

/// Submodules that are not modeled.
const UNSUPPORTED: &[(u32, u32, &str)] = &[
    (0x00C, 0x010, "GTM_AEI_ADDR_XPT"),
    (0x02C, 0x030, "GTM_AEI_STA_XPT"),
    (0x034, 0x040, "GTM bridge pointers and MCS access"),
    (0x05C, 0x080, "TIM external capture"),
    (0x080, 0x0B0, "GTM_TOMi_OUT and GTM_ATOMi_OUT"),
    (0x180, 0x200, "GTM MON"),
    (0x200, 0x280, "GTM CMP"),
    (0x280, 0x300, "GTM ARU"),
    (0x400, 0x600, "GTM BRC"),
    (0x630, 0x800, "GTM error and cluster interrupt groups"),
    (0x800, 0xF00, "GTM SPE"),
    (0xF00, 0x1000, "GTM MAP and MCFG"),
    (0x1_8000, 0x2_8000, "GTM PSM"),
    (0x2_8000, 0x3_8000, "GTM DPLL"),
    (0x3_8000, 0x9_F000, "GTM MCS memory"),
    (0xF_0000, 0x10_0000, "GTM MCS"),
];

/// A register of an output channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChannelReg {
    Ctrl,
    Shadow(usize),
    Compare(usize),
    Counter,
    Stat,
    Irq(IrqReg),
}

/// Registers of a TOM channel in address order. An ATOM has RDADDR before them.
const CHANNEL_REGS: [ChannelReg; 11] = [
    ChannelReg::Ctrl,
    ChannelReg::Shadow(0),
    ChannelReg::Shadow(1),
    ChannelReg::Compare(0),
    ChannelReg::Compare(1),
    ChannelReg::Counter,
    ChannelReg::Stat,
    ChannelReg::Irq(IrqReg::Notify),
    ChannelReg::Irq(IrqReg::Enable),
    ChannelReg::Irq(IrqReg::Force),
    ChannelReg::Irq(IrqReg::Mode),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputReg {
    Channel(usize, ChannelReg),
    Group(usize, GroupReg),
}

/// Whether a register shows a running counter.
pub fn counts(offset: u32) -> bool {
    match offset {
        0x100..0x12C => true,
        // CNT and TDUC
        TIM..0x5000 => matches!(offset & 0x7F, 0x08 | 0x14),
        TOM..0x1_8000 => offset & 0x3F == 0x14,
        ATOM..0xF_0000 => offset & 0x7F == 0x18,
        _ => false,
    }
}

impl Gtm {
    fn tom_reg(&self, offset: u32) -> Option<OutputReg> {
        let (module, rest) = ((offset / MODULE) as usize, offset % MODULE);
        let (channel, reg) = ((rest / 0x40) as usize, rest % 0x40);
        let n = self.config.output_channel(false, module, channel)?;
        if let Some(&reg) = CHANNEL_REGS.get(reg as usize / 4) {
            return Some(OutputReg::Channel(n, reg));
        }
        let reg = match rest & 0x1FF {
            0x30 => GroupReg::Global,
            0x34 => GroupReg::TimeBase,
            0x38 => GroupReg::ForceUpdate,
            0x3C => GroupReg::IntTrig,
            0x70 => GroupReg::EndisCtrl,
            0x74 => GroupReg::EndisStat,
            0x78 => GroupReg::OutenCtrl,
            0x7C => GroupReg::OutenStat,
            _ => return None,
        };
        Some(OutputReg::Group(n / 8, reg))
    }
    fn atom_reg(&self, offset: u32) -> Result<OutputReg, Fault> {
        let (module, rest) = ((offset / MODULE) as usize, offset % MODULE);
        let (channel, reg) = ((rest / 0x80) as usize, rest % 0x80);
        let n = self
            .config
            .output_channel(true, module, channel)
            .ok_or(Fault::Denied)?;
        if reg < 0x40 {
            let index = (reg as usize / 4)
                .checked_sub(1)
                .ok_or(Fault::Unsupported("ATOM access to the ARU"))?;
            let reg = CHANNEL_REGS.get(index).ok_or(Fault::Denied)?;
            return Ok(OutputReg::Channel(n, *reg));
        }
        let reg = match rest {
            0x40 => GroupReg::Global,
            0x44 => GroupReg::EndisCtrl,
            0x48 => GroupReg::EndisStat,
            0x4C => GroupReg::TimeBase,
            0x50 => GroupReg::OutenCtrl,
            0x54 => GroupReg::OutenStat,
            0x58 => GroupReg::ForceUpdate,
            0x5C => GroupReg::IntTrig,
            _ => return Err(Fault::Denied),
        };
        Ok(OutputReg::Group(n / 8, reg))
    }
    fn output_reg(&self, offset: u32) -> Option<Result<OutputReg, Fault>> {
        match offset {
            TOM..0x1_8000 => Some(self.tom_reg(offset - TOM).ok_or(Fault::Denied)),
            ATOM..0xF_0000 => Some(self.atom_reg(offset - ATOM)),
            _ => None,
        }
    }
    /// The dead time unit and its register.
    fn dtm_reg(&self, offset: u32) -> Option<(usize, u32)> {
        let (module, rest) = ((offset / 0x400) as usize, offset % 0x400);
        let (toms, atoms) = (self.config.tom_dtms, self.config.atom_dtms);
        let unit = match rest / 0x40 {
            n @ 0..=1 if module < toms => 2 * module + n as usize,
            n @ 4..=5 if module < atoms => 2 * (toms + module) + n as usize - 4,
            _ => return None,
        };
        Some((unit, rest % 0x40))
    }

    pub(super) fn load_register(&self, offset: u32, width: Width) -> Result<u32, Fault> {
        if (WRAPPER..WRAPPER_END).contains(&offset) {
            return extract(offset, width, self.load_wrapper(offset & !3)?);
        }
        word_access(offset, width)?;
        if let Some(reg) = self.output_reg(offset) {
            return self.load_output(reg?);
        }
        let s = &self.state;
        match offset {
            0x000 => self
                .config
                .revision
                .ok_or(Fault::Unsupported("GTM_REV of this device")),
            0x004 => Ok(0),
            0x008 => Ok(s.ctrl),
            0x010 | 0x018 => Ok(0),
            0x014 => Ok(s.irq[0]),
            0x01C => Ok(s.irq[1]),
            0x020 => Ok(0),
            0x024 => Err(Fault::Unsupported("GTM_HW_CONF")),
            0x028 => Ok(0),
            0x030 => Ok(s.bridge),
            0x040..0x05C => {
                let tim = s.tims.get((offset - 0x40) as usize / 4);
                Ok(tim.ok_or(Fault::Denied)?.aux)
            }
            0x0B0 => Ok(s.clusters),
            TIM..0x5000 => self.load_tim(((offset - TIM) / MODULE) as usize, offset % MODULE),
            TBU..0x12C => s.tbu.read(offset - TBU, s.now, &s.cmu, s.cluster(0)),
            CMU..0x350 => s.cmu.read(offset - CMU),
            0x600..0x630 => self.load_icm(offset - 0x600),
            CCM..0xE_4000 => self.load_ccm(offset - CCM),
            CDTM..ATOM => {
                let (unit, reg) = self.dtm_reg(offset - CDTM).ok_or(Fault::Denied)?;
                s.dtms.get(unit).ok_or(Fault::Denied)?.read(reg)
            }
            _ => Err(unmodeled(offset)),
        }
    }

    pub(super) fn store_register(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), Fault> {
        if (WRAPPER..WRAPPER_END).contains(&offset) {
            return self.store_wrapper(offset & !3, Lanes::new(offset, width, data)?, ctx);
        }
        word_access(offset, width)?;
        if let Some(reg) = self.output_reg(offset) {
            return self.store_output(reg?, data, ctx);
        }
        match offset {
            0x004 => {
                if bit(data, 0) && !protected(self.state.ctrl) {
                    self.clear(false, ctx);
                }
            }
            0x008 => self.state.ctrl = data & 0x1F3,
            0x010 | 0x018 => {}
            0x014 => self.state.irq[0] = data & 0x1FF,
            0x01C => self.state.irq[1] = data & 3,
            0x020 if data == 0 => {}
            0x028 if data == 0 => {}
            0x020 => return Err(Fault::Unsupported("GTM error interrupt")),
            0x028 => return Err(Fault::Unsupported("TIM auxiliary input selection")),
            // BRG_RST ends by itself.
            0x030 => self.state.bridge = data & 0x7,
            0x0B0 => {
                let known = (1u32 << (2 * self.config.clusters.len())) - 1;
                self.with_clocks(|s| s.clusters = data & known);
            }
            0x040..0x05C => self.store_tim_aux((offset - 0x40) as usize / 4, data, ctx)?,
            TIM..0x5000 => {
                let tim = ((offset - TIM) / MODULE) as usize;
                self.store_tim(tim, offset % MODULE, data, ctx)?;
            }
            TBU..0x12C => self.with_clocks(|s| s.tbu.write(offset - TBU, data))?,
            CMU..0x350 => self.with_clocks(|s| s.cmu.write(offset - CMU, data, s.now))?,
            CCM..0xE_4000 => self.store_ccm(offset - CCM, data)?,
            CDTM..ATOM => {
                let (unit, reg) = self.dtm_reg(offset - CDTM).ok_or(Fault::Denied)?;
                let dtm = self.state.dtms.get_mut(unit).ok_or(Fault::Denied)?;
                dtm.write(reg, data)?;
                self.route_dtm(unit, ctx);
            }
            _ => return Err(unmodeled(offset)),
        }
        Ok(())
    }

    fn load_output(&self, reg: OutputReg) -> Result<u32, Fault> {
        match reg {
            OutputReg::Channel(n, reg) => {
                let slot = self.state.outputs.get(n).ok_or(Fault::Denied)?;
                let c = &slot.channel;
                Ok(match reg {
                    ChannelReg::Ctrl => c.ctrl,
                    ChannelReg::Shadow(unit) => c.sr[unit],
                    ChannelReg::Compare(unit) => c.cm[unit],
                    ChannelReg::Counter => self.live_counter(n),
                    ChannelReg::Stat => u32::from(c.pin()),
                    ChannelReg::Irq(reg) => slot.irq.read(reg),
                })
            }
            OutputReg::Group(g, reg) => {
                let states = |enabled: fn(&super::OutputSlot) -> bool| {
                    let slots = self.state.outputs.iter().skip(8 * g).take(8);
                    let bits = slots
                        .enumerate()
                        .map(|(n, s)| u32::from(enabled(s)) << n)
                        .sum();
                    read_enables(bits, 8)
                };
                Ok(match reg {
                    GroupReg::EndisStat => states(|s| s.channel.enabled),
                    GroupReg::OutenStat => states(|s| s.channel.output_enabled),
                    _ => self.state.groups.get(g).ok_or(Fault::Denied)?.read(reg),
                })
            }
        }
    }
    /// CN0 at the current tick.
    fn live_counter(&self, n: usize) -> u32 {
        let Some(slot) = self.state.outputs.get(n) else {
            return 0;
        };
        let edges = self
            .channel_clock(n)
            .map_or(slot.seen, |c| c.edges(self.state.now));
        let mut channel = slot.channel.clone();
        channel.advance(edges.saturating_sub(slot.seen), false, self.updates(n));
        channel.counter()
    }

    fn store_output(&mut self, reg: OutputReg, data: u32, ctx: &mut Ctx) -> Result<(), Fault> {
        match reg {
            OutputReg::Channel(n, reg) => self.store_channel(n, reg, data, ctx),
            OutputReg::Group(g, reg) => self.store_group(g, reg, data, ctx),
        }
    }
    fn store_channel(
        &mut self,
        n: usize,
        reg: ChannelReg,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), Fault> {
        let none = Outcome::default();
        match reg {
            ChannelReg::Ctrl => {
                check_ctrl(data, n >= self.config.tom_channels())?;
                self.modify(n, ctx, |s| {
                    s.channel.write_ctrl(data);
                    none
                });
            }
            ChannelReg::Shadow(unit) => self.modify(n, ctx, |s| {
                s.channel.sr[unit] = data & s.channel.max();
                none
            }),
            ChannelReg::Compare(unit) => self.modify(n, ctx, |s| {
                s.channel.write_compare(unit, data);
                none
            }),
            ChannelReg::Counter => self.modify(n, ctx, |s| {
                s.channel.write_counter(data);
                none
            }),
            ChannelReg::Stat => return Err(Fault::Denied),
            ChannelReg::Irq(reg) => {
                let open = !protected(self.state.ctrl);
                self.with_irq(n, ctx, |irq| irq.write(reg, data, 3, open));
            }
        }
        Ok(())
    }
    fn store_group(
        &mut self,
        g: usize,
        reg: GroupReg,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), Fault> {
        if reg == GroupReg::TimeBase && field(data, 25, 2) == 3 {
            return Err(Fault::Unsupported("trigger by TBU channel 3"));
        }
        let group = self.state.groups.get_mut(g).ok_or(Fault::Denied)?;
        group.write(reg, data);
        for n in 8 * g..8 * g + 8 {
            let k = n as u32 & 7;
            let pair = field(data, 2 * k, 2);
            match reg {
                GroupReg::EndisStat if matches!(pair, 1 | 2) => self.modify(n, ctx, |s| {
                    s.channel.enable(pair == 2);
                    Outcome::default()
                }),
                GroupReg::OutenStat if matches!(pair, 1 | 2) => self.modify(n, ctx, |s| {
                    s.channel.output_enabled = pair == 2;
                    Outcome::default()
                }),
                GroupReg::Global => {
                    if bit(data, 8 + k) {
                        self.reset_output(n, ctx);
                    }
                    // A new update enable can end the rest of a stopped counter.
                    self.sync(n, false);
                    self.plan(n);
                }
                _ => {}
            }
        }
        if reg == GroupReg::Global && bit(data, 0) {
            self.trigger_group(g, ctx);
        }
        Ok(())
    }
    /// RST_CHx of the global control register.
    fn reset_output(&mut self, n: usize, ctx: &mut Ctx) {
        let atom = n >= self.config.tom_channels();
        if let Some(slot) = self.state.outputs.get_mut(n) {
            slot.channel = super::Output::new(atom);
            slot.irq = super::Irq::default();
        }
        self.restart_edges(n);
        self.plan(n);
        self.route(n, ctx);
    }

    /// Interrupt concentrator: the pending flags of all channels.
    fn load_icm(&self, offset: u32) -> Result<u32, Fault> {
        let toms = self.config.tom_channels();
        let first = match offset / 4 {
            n @ 2..=3 => {
                let tims = self.state.tims.iter().skip(4 * (n as usize - 2)).take(4);
                return Ok(tims.zip(0..).map(|(t, k)| t.pending() << (8 * k)).sum());
            }
            n @ 6..=8 => 32 * (n as usize - 6),
            n @ 9..=11 => toms + 32 * (n as usize - 9),
            _ => {
                return Err(Fault::Unsupported(
                    "interrupt groups of unsupported GTM submodules",
                ));
            }
        };
        let end = if offset / 4 < 9 {
            toms
        } else {
            self.config.output_channels()
        };
        Ok((first..end.min(first + 32))
            .zip(0..)
            .filter(|&(n, _)| self.state.outputs[n].irq.pending())
            .map(|(_, k)| 1 << k)
            .sum())
    }

    fn load_ccm(&self, offset: u32) -> Result<u32, Fault> {
        let (cluster, reg) = ((offset / 0x200) as usize, offset % 0x200);
        let config = self.config.clusters.get(cluster).ok_or(Fault::Denied)?;
        match reg {
            0x1F0 | 0x1F4 => Ok(0),
            0x1F8 => Ok(*config),
            0x1E8 => {
                let first = self.config.output_channel(false, cluster, 0);
                let first = first.ok_or(Fault::Denied)?;
                let slots = self.state.outputs.iter().skip(first).take(16);
                let out: u32 = slots
                    .zip(0..)
                    .map(|(s, k)| u32::from(s.channel.pin()) << k)
                    .sum();
                Ok(out | (!out & 0xFFFF) << 16)
            }
            _ => Err(Fault::Unsupported("GTM cluster configuration")),
        }
    }
    fn store_ccm(&mut self, offset: u32, data: u32) -> Result<(), Fault> {
        let (cluster, reg) = ((offset / 0x200) as usize, offset % 0x200);
        let config = self.config.clusters.get(cluster).ok_or(Fault::Denied)?;
        match reg {
            0x1F0 | 0x1F4 if data == 0 => Ok(()),
            0x1F8 if data == *config => Ok(()),
            0x1E8 | 0x1EC => Err(Fault::Denied),
            _ => Err(Fault::Unsupported("GTM cluster configuration")),
        }
    }

    fn load_wrapper(&self, offset: u32) -> Result<u32, Fault> {
        let s = &self.state;
        if let Some(reg) = kernel_reg(offset) {
            return Ok(s.kernel.read(reg));
        }
        match offset {
            0x9_FD40..0x9_FD60 => {
                let tim = s.tims.get((offset - 0x9_FD40) as usize / 4);
                Ok(tim.ok_or(Fault::Denied)?.select)
            }
            0x9_FD60..0x9_FE00 => select_word(&s.tout, offset - 0x9_FD60),
            0x9_FE40..0x9_FE68 => select_word(&s.adc, offset - 0x9_FE40),
            _ => Err(wrapper_fault(offset)),
        }
    }
    fn store_wrapper(&mut self, offset: u32, lanes: Lanes, ctx: &mut Ctx) -> Result<(), Fault> {
        if let Some(reg) = kernel_reg(offset) {
            match self.state.kernel.write(reg, lanes, ctx)? {
                KernelAction::None => {}
                KernelAction::ClockGate => self.gate(ctx),
                KernelAction::Reset => self.clear(false, ctx),
            }
            return Ok(());
        }
        let (registers, index, first) = match offset {
            0x9_FD40..0x9_FD60 => {
                let tim = (offset - 0x9_FD40) as usize / 4;
                let old = self.state.tims.get(tim).ok_or(Fault::Denied)?.select;
                self.store_tim_select(tim, lanes.merge(old, u32::MAX), ctx);
                return Ok(());
            }
            0x9_FD60..0x9_FE00 => {
                let n = (offset - 0x9_FD60) as usize / 4;
                (&mut self.state.tout, n, 8 * n)
            }
            0x9_FE40..0x9_FE68 => {
                let n = (offset - 0x9_FE40) as usize / 4;
                let unit = self.connections.tout.len() + n / 2 * ADC_TRIGGERS_PER_UNIT;
                (&mut self.state.adc, n, unit + n % 2 * 8)
            }
            _ => return Err(wrapper_fault(offset)),
        };
        let word = registers.get_mut(index).ok_or(Fault::Denied)?;
        let old = *word;
        *word = lanes.merge(old, u32::MAX);
        let changed = old ^ *word;
        self.index_users();
        for k in 0..8 {
            if field(changed, 4 * k, 4) != 0 {
                let user = first + k as usize;
                if self.consumer_source(user) == Some(config::Source::Reserved) {
                    ctx.unsupported("a reserved GTM output selection");
                }
                self.emit(user, ctx);
            }
        }
        Ok(())
    }
}

fn select_word(registers: &[u32], offset: u32) -> Result<u32, Fault> {
    registers
        .get(offset as usize / 4)
        .copied()
        .ok_or(Fault::Denied)
}

fn kernel_reg(offset: u32) -> Option<KernelReg> {
    Some(match offset - WRAPPER {
        0x00 => KernelReg::Clc,
        0x04 => KernelReg::ResetClear,
        0x08 => KernelReg::Reset0,
        0x0C => KernelReg::Reset1,
        0x10 => KernelReg::Access0,
        0x14 => KernelReg::Access1,
        0x38 => KernelReg::Suspend,
        _ => return None,
    })
}
fn wrapper_fault(offset: u32) -> Fault {
    match offset - WRAPPER {
        0x18..0x38 => Fault::Unsupported("GTM OCDS trace and trigger"),
        0x100.. => {
            Fault::Unsupported("GTM connections to DSADC, SCU, MSC, PSI5, CAN and DTM inputs")
        }
        _ => Fault::Denied,
    }
}
fn word_access(offset: u32, width: Width) -> Result<(), Fault> {
    (width == Width::Word && offset.is_multiple_of(4))
        .then_some(())
        .ok_or(Fault::Denied)
}
fn unmodeled(offset: u32) -> Fault {
    UNSUPPORTED
        .iter()
        .find(|(from, to, _)| (*from..*to).contains(&offset))
        .map_or(Fault::Denied, |(_, _, what)| Fault::Unsupported(what))
}

/// Rejects settings of a channel that are not modeled.
fn check_ctrl(data: u32, atom: bool) -> Result<(), Fault> {
    const COMMON: &[(u32, &str)] = &[
        (1 << 7, "trigger output by a match with SR0"),
        (1 << 15, "extended clock sources of a TOM or ATOM"),
        (3 << 22, "TIM external capture as TOM or ATOM trigger"),
    ];
    const TOM: &[(u32, &str)] = &[
        (1 << 25, "SPE trigger"),
        (1 << 27, "bit reversal of a TOM counter"),
        (1 << 28, "SPE output mode"),
        (1 << 29, "gated counter mode"),
    ];
    const ATOM: &[(u32, &str)] = &[
        (1 << 3, "ATOM input from the ARU"),
        (1 << 6, "bit reversal of an ATOM counter"),
        (1 << 29, "external forced update"),
        (1 << 30, "ATOM mode SOMB"),
    ];
    let own = if atom { ATOM } else { TOM };
    let hit = COMMON.iter().chain(own).find(|(bits, _)| data & bits != 0);
    if let Some((_, what)) = hit {
        return Err(Fault::Unsupported(what));
    }
    if !atom && field(data, 12, 3) > 5 {
        return Err(Fault::Unsupported("trigger signals as TOM clock"));
    }
    if atom && matches!(data & 3, 1 | 3) {
        return Err(Fault::Unsupported("ATOM modes SOMC and SOMS"));
    }
    if bit(data, 26) && field(data, 18, 2) != 0 {
        return Err(Fault::Unsupported("one-shot up and down counting"));
    }
    Ok(())
}
