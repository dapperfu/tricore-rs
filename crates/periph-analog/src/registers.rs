//! Address map, access protection and register access.
use crate::{
    Evadc,
    bits::{Fault, Guard, Lanes, bit, extract, flag},
    fast::FastReg,
    group::{Calibration, QUEUES},
    queue::Entry,
};
use sim_periph::{Ctx, ResetKind};
use tricore_memory::{Access, BusError, Width};

type Result<T> = std::result::Result<T, Fault>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reg {
    Clc,
    Id,
    Ocs,
    KrstClr,
    Krst1,
    Krst0,
    Accen,
    GlobCfg,
    Protection(usize),
    EmuxSel,
    GlobClass(usize),
    GlobBound,
    GlobFlag,
    GlobNode,
    GlobTest,
    GlobTestEnable,
    GlobRcr,
    GlobRes,
    GlobResDebug,
    Group(usize, GroupReg),
    Fast(usize, FastReg),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GroupReg {
    TriggerCounter,
    ArbCfg,
    ArbPr,
    AnCfg,
    Class(usize),
    Alias,
    Bound,
    SynCtr,
    Queue(usize, QueueReg),
    Flag(Event),
    FlagClear(Event),
    ChannelNodes(usize),
    ResultNodes(usize),
    SourceNodes,
    Activate,
    EmuxCtr,
    EmuxChannels,
    ValidFlags,
    Channel(u8),
    ResultControl(u8),
    Result(u8),
    ResultDebug(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Channel,
    Result,
    Source,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueueReg {
    Control,
    Mode,
    Status,
    First,
    /// QINR for writes.
    Input,
    Backup,
    TimerMode,
    TimerStatus,
}

fn group_reg(offset: u32, channels: u8) -> Option<GroupReg> {
    use GroupReg::*;
    let index = (offset / 4 % 16) as u8;
    Some(match offset {
        0x010 => TriggerCounter,
        0x080 => ArbCfg,
        0x084 => ArbPr,
        0x088 => AnCfg,
        0x0A0 | 0x0A4 => Class(usize::from(offset == 0xA4)),
        0x0B0 => Alias,
        0x0B8 => Bound,
        0x0C0 => SynCtr,
        0x100..0x160 => {
            let reg = match offset % 0x20 {
                0x00 => QueueReg::Control,
                0x04 => QueueReg::Mode,
                0x08 => QueueReg::Status,
                0x0C => QueueReg::First,
                0x10 => QueueReg::Input,
                0x14 => QueueReg::Backup,
                0x18 => QueueReg::TimerMode,
                _ => QueueReg::TimerStatus,
            };
            Queue(((offset - 0x100) / 0x20) as usize, reg)
        }
        0x180 => Flag(Event::Channel),
        0x184 => Flag(Event::Result),
        0x188 => Flag(Event::Source),
        0x190 => FlagClear(Event::Channel),
        0x194 => FlagClear(Event::Result),
        0x198 => FlagClear(Event::Source),
        0x1A0 | 0x1A4 => ChannelNodes(usize::from(offset == 0x1A4)),
        0x1B0 | 0x1B4 => ResultNodes(usize::from(offset == 0x1B4)),
        0x1C0 => SourceNodes,
        0x1C8 => Activate,
        0x1F0 => EmuxCtr,
        0x1F4 => EmuxChannels,
        0x1F8 => ValidFlags,
        0x200..0x240 if index < channels => Channel(index),
        0x280..0x2C0 => ResultControl(index),
        0x300..0x340 => Result(index),
        0x380..0x3C0 => ResultDebug(index),
        _ => return None,
    })
}

impl Evadc {
    fn decode(&self, offset: u32) -> Option<Reg> {
        let word = offset & !3;
        Some(match word {
            0x00 => Reg::Clc,
            0x08 => Reg::Id,
            0x28 => Reg::Ocs,
            0x2C => Reg::KrstClr,
            0x30 => Reg::Krst1,
            0x34 => Reg::Krst0,
            0x3C => Reg::Accen,
            0x80 => Reg::GlobCfg,
            0x88 | 0x8C | 0x90 => Reg::Protection(((word - 0x88) / 4) as usize),
            0xA0 | 0xA4 => Reg::GlobClass(usize::from(word == 0xA4)),
            0xB8 => Reg::GlobBound,
            0xE0 => Reg::GlobFlag,
            0x140 => Reg::GlobNode,
            0x160 => Reg::GlobTest,
            0x164 => Reg::GlobTestEnable,
            0x280 => Reg::GlobRcr,
            0x300 => Reg::GlobRes,
            0x380 => Reg::GlobResDebug,
            0x3F0 => Reg::EmuxSel,
            0x400..0x3400 => {
                let index = self.index((word / 0x400 - 1) as u8)?;
                let channels = self.config.groups[index].channels;
                Reg::Group(index, group_reg(word % 0x400, channels)?)
            }
            0x3400..0x3C00 => {
                let n = ((word - 0x3400) / 0x100) as usize;
                (n < self.state.fast.len()).then_some(())?;
                Reg::Fast(n, FastReg::at(word % 0x100)?)
            }
            _ => return None,
        })
    }

    /// The register value without side effects.
    fn value(&self, reg: Reg) -> Result<u32> {
        let s = &self.state;
        Ok(match reg {
            Reg::Clc => s.clc & 8 | if s.disabled() { 3 } else { 0 },
            Reg::Id => return Err(Fault::Unsupported("EVADC_ID: value not in a local source")),
            Reg::Ocs => s.ocs | flag(s.frozen && s.suspend_mode() != 0, 29),
            Reg::KrstClr => 0,
            Reg::Krst1 => s.reset_requests & 1,
            Reg::Krst0 => s.reset_requests >> 1 & 1 | flag(s.reset_done, 1),
            Reg::Accen => s.accen,
            Reg::GlobCfg => s.global.config,
            Reg::Protection(n) => s.protection[n],
            Reg::EmuxSel => s.emux_select,
            Reg::GlobClass(n) => s.global.classes[n],
            Reg::GlobBound => s.global.bound,
            Reg::GlobFlag => flag(s.global.event, 8),
            Reg::GlobNode => s.global.nodes,
            Reg::GlobTest => 0,
            Reg::GlobTestEnable => s.global.test_enable,
            Reg::GlobRcr => s.global.rcr,
            Reg::GlobRes | Reg::GlobResDebug => s.global.result.global_word(),
            Reg::Group(index, reg) => self.group_value(index, reg),
            Reg::Fast(n, reg) => s.fast[n].read(reg),
        })
    }
    fn group_value(&self, index: usize, reg: GroupReg) -> u32 {
        let g = &self.state.groups[index];
        match reg {
            GroupReg::ArbCfg => g.arbcfg(),
            GroupReg::ArbPr => g.arbpr,
            GroupReg::AnCfg => g.ancfg,
            GroupReg::Class(n) => g.classes[n],
            GroupReg::Alias => g.alias,
            GroupReg::Bound => g.bound,
            GroupReg::SynCtr => g.synctr,
            GroupReg::Queue(n, reg) => {
                let q = &g.queues[n];
                match reg {
                    QueueReg::Control => q.control(g.trigger_level(n), g.gate(n)),
                    QueueReg::Mode => q.mode(),
                    QueueReg::Status => q.status(g.gate(n)),
                    QueueReg::First => q.first(),
                    QueueReg::Backup => q.backup(),
                    QueueReg::Input | QueueReg::TimerMode | QueueReg::TimerStatus => 0,
                }
            }
            GroupReg::Flag(Event::Channel) => g.channel_flags,
            GroupReg::Flag(Event::Result) => g.result_flags,
            GroupReg::Flag(Event::Source) => g.source_flags,
            GroupReg::ChannelNodes(n) => g.channel_nodes[n],
            GroupReg::ResultNodes(n) => g.result_nodes[n],
            GroupReg::SourceNodes => g.source_nodes,
            GroupReg::EmuxCtr => g.emux.control(),
            GroupReg::EmuxChannels => g.emux.channels(),
            GroupReg::ValidFlags => g.results.valid_flags(),
            GroupReg::Channel(n) => g.channel_control(n),
            GroupReg::ResultControl(n) => g.results.control(n),
            GroupReg::Result(n) | GroupReg::ResultDebug(n) => g.results.register(n).group_word(),
            GroupReg::TriggerCounter | GroupReg::FlagClear(_) | GroupReg::Activate => 0,
        }
    }

    /// Kernel registers answer only while the module clock is on.
    fn reachable(&self, offset: u32) -> Result<Reg> {
        let reg = self.decode(offset).ok_or(Fault::Denied)?;
        if offset >= 0x80 && self.state.disabled() {
            return Err(Fault::Denied);
        }
        Ok(reg)
    }
    pub(crate) fn peek_register(&self, offset: u32, width: Width) -> Option<u32> {
        let word = self.value(self.reachable(offset).ok()?).ok()?;
        extract(offset, width, word)
    }
    pub(crate) fn read_register(
        &mut self,
        offset: u32,
        width: Width,
        ctx: &mut Ctx,
    ) -> std::result::Result<u32, BusError> {
        let fail = |fault: Fault| fault.at(offset, width, Access::Read);
        let reg = self.reachable(offset).map_err(fail)?;
        let word = self.value(reg).map_err(fail)?;
        let data = extract(offset, width, word).ok_or_else(|| fail(Fault::Denied))?;
        self.state.consumed = match reg {
            Reg::GlobRes => self.state.global.result.read(),
            Reg::Fast(n, FastReg::Flag) => self.state.fast[n].take_valid(),
            Reg::Group(index, GroupReg::Result(n)) => {
                let (taken, arrived) = self.state.groups[index].results.read(n);
                self.result_events(index, arrived, ctx);
                taken
            }
            _ => false,
        };
        if self.state.consumed {
            self.settle(ctx);
        }
        Ok(data)
    }

    pub(crate) fn write_register(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> std::result::Result<(), BusError> {
        let fail = |fault: Fault| fault.at(offset, width, Access::Write);
        let reg = self.reachable(offset).map_err(fail)?;
        let w = Lanes::new(offset, width, data).ok_or_else(|| fail(Fault::Denied))?;
        self.stale = true;
        self.check_write(reg, ctx)
            .and_then(|()| self.write_word(reg, w, ctx))
            .map_err(fail)?;
        self.settle(ctx);
        Ok(())
    }

    fn check_write(&self, reg: Reg, ctx: &Ctx) -> Result<()> {
        let guard = match reg {
            Reg::Clc | Reg::KrstClr | Reg::Krst0 | Reg::Krst1 => Guard::Endinit,
            Reg::Accen | Reg::Protection(_) => Guard::Safety,
            Reg::Ocs => Guard::Supervisor,
            _ => {
                let master = u32::from(ctx.requester().master.0);
                let blocked = self
                    .protected_by(reg)
                    .is_some_and(|(word, n)| bit(self.state.protection[word], n));
                let allowed = master < 32 && bit(self.state.accen, master) && !blocked;
                return allowed.then_some(()).ok_or(Fault::Denied);
            }
        };
        guard.check(ctx)
    }
    /// The ACCPROT register and bit that protect a register, as in the iLLD list of protections.
    fn protected_by(&self, reg: Reg) -> Option<(usize, u32)> {
        use GroupReg::*;
        Some(match reg {
            Reg::Group(index, reg) => {
                let number = u32::from(self.config.groups[index].number);
                match reg {
                    Channel(_) => (0, number),
                    ArbCfg | ArbPr | Class(_) | SynCtr => (0, 16 + number),
                    Flag(_) | ChannelNodes(_) | ResultNodes(_) | SourceNodes | Activate => {
                        (1, number)
                    }
                    ResultControl(_) | Bound | Result(_) => (1, 16 + number),
                    EmuxCtr => (2, 17),
                    _ => return None,
                }
            }
            Reg::Fast(n, _) => (2, n as u32),
            Reg::GlobCfg => (2, 16),
            Reg::EmuxSel => (2, 17),
            Reg::GlobTest => (2, 18),
            _ => return None,
        })
    }

    fn write_word(&mut self, reg: Reg, w: Lanes, ctx: &mut Ctx) -> Result<()> {
        let s = &mut self.state;
        match reg {
            Reg::Clc => {
                let clc = w.merge(s.clc, 9);
                self.change_clock(ctx, |s| s.clc = clc);
            }
            Reg::Ocs => {
                let ocs = w.merge_if(s.ocs, 0x0F00_0000, 28);
                let ocs = w.merge_if(ocs, 7, 3);
                self.change_clock(ctx, |s| s.ocs = ocs);
            }
            Reg::KrstClr => s.reset_done &= !w.strobe(0),
            Reg::Krst0 | Reg::Krst1 => {
                let n = u32::from(reg == Reg::Krst0);
                s.reset_requests =
                    s.reset_requests & !(1 << n) | w.merge(s.reset_requests >> n, 1) << n;
                if s.reset_requests == 3 {
                    self.reset_all(ResetKind::Module, ctx);
                    self.state.reset_done = true;
                }
            }
            Reg::Accen => s.accen = w.merge(s.accen, u32::MAX),
            Reg::GlobCfg => {
                s.global.config = w.merge_if(s.global.config, 0x7000, 15);
                if w.strobe(31) {
                    for g in s.groups.iter_mut().filter(|g| g.mode != 0) {
                        if g.calibration == Calibration::Idle {
                            g.calibration = Calibration::Pending;
                        }
                    }
                }
            }
            Reg::Protection(n) => {
                let groups: u32 = self.config.groups.iter().map(|g| 1 << g.number).sum();
                let writable = match n {
                    0 | 1 => groups | groups << 16,
                    _ => 0x7_0000 | ((1 << s.fast.len()) - 1),
                };
                s.protection[n] = w.merge(s.protection[n], writable);
            }
            Reg::EmuxSel => s.emux_select = w.merge(s.emux_select, 0xFF),
            Reg::GlobClass(n) => s.global.classes[n] = w.merge(s.global.classes[n], CLASS),
            Reg::GlobBound => s.global.bound = w.merge(s.global.bound, BOUND),
            Reg::GlobFlag => {
                if w.strobe(8) {
                    self.global_event(true, ctx);
                }
                if w.strobe(24) {
                    self.state.global.event = false;
                }
            }
            Reg::GlobNode => s.global.nodes = w.merge(s.global.nodes, 0xF_0000),
            Reg::GlobTest => {
                // CDEN, PDD, MDPD and MDPU with their write controls set.
                let used = w.strobe(15) && w.strobe(8) || w.strobe(23) && w.ones() & 0x7_0000 != 0;
                if used {
                    return Err(Fault::Unsupported("EVADC_GLOBTF: global test functions"));
                }
            }
            Reg::GlobTestEnable => s.global.test_enable = w.merge(s.global.test_enable, 0xFFF),
            Reg::GlobRcr => s.global.rcr = w.merge(s.global.rcr, 0x810F_0000),
            Reg::GlobRes => {
                if w.strobe(31) {
                    s.global.result.clear();
                }
            }
            Reg::Id | Reg::GlobResDebug => return Err(Fault::Denied),
            Reg::Group(index, reg) => return self.write_group(index, reg, w, ctx),
            Reg::Fast(n, reg) => self.write_fast(n, reg, w, ctx),
        }
        Ok(())
    }

    fn write_group(&mut self, index: usize, reg: GroupReg, w: Lanes, ctx: &mut Ctx) -> Result<()> {
        let g = &mut self.state.groups[index];
        match reg {
            GroupReg::TriggerCounter => {
                if w.ones() != 0 {
                    return Err(Fault::Unsupported(
                        "EVADC_GxTRCTR: trigger sequence counter",
                    ));
                }
            }
            GroupReg::ArbCfg => g.requested_mode = w.merge(g.requested_mode, 3),
            GroupReg::ArbPr => g.arbpr = w.merge(g.arbpr, 0x0700_0BBB),
            GroupReg::AnCfg => g.ancfg = w.merge(g.ancfg, 0x03FF_007F),
            GroupReg::Class(n) => g.classes[n] = w.merge(g.classes[n], CLASS),
            GroupReg::Alias => g.alias = w.merge(g.alias, 0x1F1F),
            GroupReg::Bound => g.bound = w.merge(g.bound, BOUND),
            GroupReg::SynCtr => g.synctr = w.merge(g.synctr, 0x73),
            GroupReg::Queue(n, reg) => match reg {
                QueueReg::Control => {
                    if w.strobe(31) && w.strobe(28) {
                        return Err(Fault::Unsupported("EVADC_GxQCTRLi.TMEN: queue timer"));
                    }
                    g.queues[n].write_control(w);
                }
                QueueReg::Mode => g.queues[n].write_mode(w),
                QueueReg::Input => g.queues[n].push(Entry::new(w.ones())),
                QueueReg::TimerMode => {
                    if w.ones() != 0 {
                        return Err(Fault::Unsupported("EVADC_GxREQTMi: queue timer"));
                    }
                }
                QueueReg::Status | QueueReg::First | QueueReg::Backup | QueueReg::TimerStatus => {
                    return Err(Fault::Denied);
                }
            },
            GroupReg::Flag(event) => self.set_flags(index, event, w.ones(), ctx),
            GroupReg::FlagClear(Event::Channel) => g.channel_flags &= !w.ones(),
            GroupReg::FlagClear(Event::Result) => g.result_flags &= !w.ones(),
            GroupReg::FlagClear(Event::Source) => g.source_flags &= !w.ones(),
            GroupReg::ChannelNodes(n) => g.channel_nodes[n] = w.merge(g.channel_nodes[n], u32::MAX),
            GroupReg::ResultNodes(n) => g.result_nodes[n] = w.merge(g.result_nodes[n], u32::MAX),
            GroupReg::SourceNodes => g.source_nodes = w.merge(g.source_nodes, 0xFFF),
            GroupReg::Activate => {
                // AGSR is in bits 0 to 3 and ASSR in bits 8 to 11, pointers 0 to 3 and 4 to 7.
                for n in (0..4).filter(|&n| w.strobe(n)) {
                    self.notify(index, n, ctx);
                }
                for n in (0..4).filter(|&n| w.strobe(8 + n)) {
                    self.notify(index, 4 + n, ctx);
                }
            }
            GroupReg::EmuxCtr => g.emux.write_control(w),
            GroupReg::EmuxChannels => g.emux.write_channels(w),
            GroupReg::ValidFlags => {
                for n in (0..16).filter(|&n| w.strobe(n)) {
                    g.results.clear(n as u8);
                }
            }
            GroupReg::Channel(n) => {
                let control = &mut g.chctr[usize::from(n)];
                *control = w.merge(*control, 0x703F_FFF3);
            }
            GroupReg::ResultControl(n) => {
                let control = w.merge(g.results.control(n), 0x873F_0000);
                if crate::bits::field(control, 20, 2) == 3 {
                    return Err(Fault::Unsupported("EVADC_GxRCRy.DMM: reserved value 3"));
                }
                g.results.set_control(n, control);
            }
            GroupReg::Result(n) => {
                let value = w.merge(g.results.register(n).value().into(), 0xFFFF);
                g.results.set_value(n, value as u16);
            }
            GroupReg::ResultDebug(_) => return Err(Fault::Denied),
        }
        Ok(())
    }
    /// A one written to an event flag sets it and raises the service request, as the event does.
    fn set_flags(&mut self, index: usize, event: Event, ones: u32, ctx: &mut Ctx) {
        let count = match event {
            Event::Channel => self.config.groups[index].channels.into(),
            Event::Result => 16,
            Event::Source => QUEUES as u32,
        };
        for n in (0..count).filter(|&n| bit(ones, n)) {
            match event {
                Event::Channel => self.channel_event(index, n, ctx),
                Event::Result => self.result_event(index, n, true, ctx),
                Event::Source => self.source_event(index, n, ctx),
            }
        }
    }
}

const CLASS: u32 = 0x07DF_07DF;
const BOUND: u32 = 0x0FFF_0FFF;
