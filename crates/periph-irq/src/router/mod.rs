//! Interrupt router (INT and SRC).
//!
//! Sources: TC37x User's Manual Appendix V2.0.0, chapter 16, with the same chapter for TC33x and
//! TC39x; iLLD IfxInt_regdef.h and IfxSrc_regdef.h. The family manual is not available locally.
//! Facts that come from knowledge of the architecture are named in `capabilities`.
mod node;

use crate::reg::{Fault, Guard, Lanes, extract};
use node::{ECC, Node, Provider};
use serde::{Deserialize, Serialize};
use sim_periph::{
    Capability, CapabilityStatus, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind, StateError,
};
use std::cmp::Reverse;
use std::collections::BTreeSet;
use tricore_memory::{Access, BusError, Width};

/// Offset of MODULE_SRC (F0038000H) from MODULE_INT (F0037000H), which is the model's base.
pub const SRC_OFFSET: u32 = 0x1000;

/// SRC index of SRC_GPSR00. Each broadcast group has eight nodes. All devices agree.
const GPSR_FIRST: u32 = 0x990 / 4;
/// SRC_CPUxSB, SRC_BCUSPB, SRC_XBAR0 and SRC_CERBERUSy have a debug reset (appendix, table 213).
const DEBUG_RESET_NODES: usize = 0x50 / 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RouterConfig {
    pub cpus: u8,
    /// Number of INT_SRBx registers.
    pub broadcast_groups: u8,
    /// Number of service request nodes.
    pub sources: u16,
}

impl RouterConfig {
    pub const TC33X: Self = Self::new(1, 2);
    pub const TC36X: Self = Self::new(2, 2);
    pub const TC37X: Self = Self::new(3, 3);
    pub const TC38X: Self = Self::new(4, 4);
    pub const TC39X: Self = Self::new(6, 6);

    const fn new(cpus: u8, broadcast_groups: u8) -> Self {
        RouterConfig {
            cpus,
            broadcast_groups,
            sources: 1024,
        }
    }
    /// One interrupt control unit for each CPU and one for the DMA.
    const fn icus(self) -> u32 {
        self.cpus as u32 + 1
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reg {
    Id,
    Broadcast(u32),
    Trace,
    Accen(usize),
    Lwsr(usize),
    Lasr(usize),
    Ecr,
    Source(usize),
}

#[derive(Serialize, Deserialize)]
struct State {
    nodes: Vec<Node>,
    /// LASR of each ICU.
    acknowledged: Vec<u32>,
    /// The priority each CPU was told last.
    presented: Vec<u8>,
    accen: Vec<u32>,
}

/// Active nodes of one ICU in the order of service: the last one wins.
type Queue = BTreeSet<(u8, Reverse<u16>)>;

/// Purpose: Collect service requests and present the most urgent one to each service provider.
/// Rationale: Each ICU keeps its active nodes sorted, so a change costs a tree update and never a scan of all nodes.
/// Assumptions: The DMA takes a request at once, because it holds the request in its own TSR.CH.
/// Requirements: None
/// Plans: 75@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: TC37x User's Manual Appendix V2.0.0, chapter 16
pub struct Router {
    cfg: RouterConfig,
    st: State,
    queues: Vec<Queue>,
}

impl Router {
    pub fn new(cfg: RouterConfig) -> Self {
        let icus = cfg.icus() as usize;
        Router {
            cfg,
            st: State {
                nodes: vec![Node::default(); cfg.sources.into()],
                acknowledged: vec![0; icus],
                presented: vec![0; cfg.cpus.into()],
                accen: Self::accen_reset(cfg),
            },
            queues: vec![Queue::new(); icus],
        }
    }

    /// Registers ACCEN_CONFIG, ACCEN_SRBx and ACCEN_SRC_TOSx, two words each. The words 1 have
    /// no implemented bits.
    fn accen_reset(cfg: RouterConfig) -> Vec<u32> {
        let pairs = 1 + u32::from(cfg.broadcast_groups) + cfg.icus();
        (0..pairs).flat_map(|_| [u32::MAX, 0]).collect()
    }

    /// A service request pulse for SRC register `index`, its byte offset in MODULE_SRC over four.
    pub fn request(&mut self, index: u16, ctx: &mut Ctx) {
        match self.st.nodes.get(usize::from(index)) {
            Some(n) => self.update(index.into(), n.requested(), ctx),
            None => ctx.unsupported(format!("service request node {index} does not exist")),
        }
    }

    /// A CPU enters the interrupt of `priority`. Returns the index of the served SRC register,
    /// or `None` if the request was withdrawn in the meantime.
    ///
    /// `Effect::Pending` follows in every case, because a second node of the same priority can
    /// still be active.
    pub fn acknowledge(&mut self, cpu: u8, priority: u8, ctx: &mut Ctx) -> Option<u16> {
        if cpu >= self.cfg.cpus {
            return None;
        }
        let icu = Provider::Cpu(cpu).icu();
        let winner = self.queues.get(icu).and_then(|q| {
            q.range((priority, Reverse(u16::MAX))..=(priority, Reverse(0)))
                .next_back()
                .map(|&(_, Reverse(index))| index)
        });
        if let Some(index) = winner {
            self.serve(icu, index.into(), ctx);
        }
        let priority = self.pending(cpu);
        ctx.push(Effect::Pending { cpu, priority });
        winner
    }

    /// The priority presented to a CPU. Zero is none.
    pub fn pending(&self, cpu: u8) -> u8 {
        self.winner(Provider::Cpu(cpu).icu()).map_or(0, |(p, _)| p)
    }

    fn winner(&self, icu: usize) -> Option<(u8, u16)> {
        let &(priority, Reverse(index)) = self.queues.get(icu)?.last()?;
        Some((priority, index))
    }

    fn serve(&mut self, icu: usize, index: usize, ctx: &mut Ctx) {
        let Some(&n) = self.st.nodes.get(index) else {
            return;
        };
        if let Some(lasr) = self.st.acknowledged.get_mut(icu) {
            *lasr = icu_word(n.priority(), index as u32);
        }
        self.update(index, n.served(), ctx);
    }

    /// Stores a node and keeps the queues and the CPUs in step with it.
    fn update(&mut self, index: usize, new: Node, ctx: &mut Ctx) {
        let Some(slot) = self.st.nodes.get_mut(index) else {
            return;
        };
        let old = std::mem::replace(slot, new);
        self.enqueue(index, old, false);
        if new.active() && new.provider() == Provider::Dma {
            ctx.push(Effect::Trigger {
                source: new.priority().into(),
                level: true,
            });
            return self.serve(Provider::Dma.icu(), index, ctx);
        }
        self.enqueue(index, new, true);
        for n in [old, new] {
            if let Provider::Cpu(cpu) = n.provider() {
                self.present(cpu, ctx);
            }
        }
    }

    fn enqueue(&mut self, index: usize, n: Node, insert: bool) {
        let key = (n.priority(), Reverse(index as u16));
        // Priority 0 is never served by a CPU. Reserved TOS codes have no queue.
        if n.active()
            && n.priority() != 0
            && n.provider() != Provider::Dma
            && let Some(q) = self.queues.get_mut(n.provider().icu())
        {
            if insert {
                q.insert(key);
            } else {
                q.remove(&key);
            }
        }
    }

    fn present(&mut self, cpu: u8, ctx: &mut Ctx) {
        let priority = self.pending(cpu);
        if let Some(last) = self.st.presented.get_mut(usize::from(cpu))
            && *last != priority
        {
            *last = priority;
            ctx.push(Effect::Pending { cpu, priority });
        }
    }

    fn rebuild_queues(&mut self) {
        self.queues.iter_mut().for_each(Queue::clear);
        for i in 0..self.st.nodes.len() {
            if let Some(&n) = self.st.nodes.get(i) {
                self.enqueue(i, n, true);
            }
        }
    }

    fn decode(&self, offset: u32) -> Option<Reg> {
        let word = offset & !3;
        let groups = u32::from(self.cfg.broadcast_groups);
        let array = |base: u32, count: u32| {
            let i = word.wrapping_sub(base) / 4;
            (word >= base && i < count).then_some(i)
        };
        if let Some(i) = array(SRC_OFFSET, self.cfg.sources.into()) {
            return Some(Reg::Source(i as usize));
        }
        if let Some(i) = array(0x10, groups) {
            return Some(Reg::Broadcast(i));
        }
        if let Some(i) = array(0xF0, 2) {
            return Some(Reg::Accen(i as usize));
        }
        if let Some(i) = array(0x100, 2 * groups) {
            return Some(Reg::Accen((2 + i) as usize));
        }
        if let Some(i) = array(0x180, 2 * self.cfg.icus()) {
            return Some(Reg::Accen((2 + 2 * groups + i) as usize));
        }
        if let Some(i) = array(0x200, 4 * self.cfg.icus()) {
            let icu = (i / 4) as usize;
            return match i % 4 {
                0 => Some(Reg::Lwsr(icu)),
                1 => Some(Reg::Lasr(icu)),
                2 => Some(Reg::Ecr),
                _ => None,
            };
        }
        match word {
            0x08 => Some(Reg::Id),
            0x80..=0x94 | 0xA0..=0xA8 => Some(Reg::Trace),
            _ => None,
        }
    }

    fn value(&self, reg: Reg) -> Result<u32, Fault> {
        Ok(match reg {
            Reg::Id => return Err(Fault::Unsupported("INT_ID: value not in a local source")),
            Reg::Trace => return Err(Fault::Unsupported("INT on-chip trigger (OTGM) registers")),
            Reg::Broadcast(_) | Reg::Ecr => 0,
            Reg::Accen(i) => self.st.accen.get(i).copied().unwrap_or(0),
            Reg::Lwsr(icu) => self
                .winner(icu)
                .map_or(0, |(p, i)| 1 << 31 | icu_word(p, i.into())),
            Reg::Lasr(icu) => self.st.acknowledged.get(icu).copied().unwrap_or(0),
            Reg::Source(i) => self.st.nodes.get(i).map_or(0, |n| n.bits()),
        })
    }

    fn store(&mut self, reg: Reg, w: Lanes, ctx: &mut Ctx) -> Result<(), Fault> {
        match reg {
            // nBE: the write has no effect and no bus error.
            Reg::Id | Reg::Lwsr(_) | Reg::Lasr(_) => {}
            Reg::Trace => return Err(Fault::Unsupported("INT on-chip trigger (OTGM) registers")),
            Reg::Accen(i) => {
                Guard::Safety.check(ctx)?;
                if i.is_multiple_of(2)
                    && let Some(a) = self.st.accen.get_mut(i)
                {
                    *a = w.merge(*a, u32::MAX);
                }
            }
            // No ECC error is ever captured, so the clear bits have nothing to clear.
            Reg::Ecr => Guard::Supervisor.check(ctx)?,
            Reg::Broadcast(group) => {
                Guard::Supervisor.check(ctx)?;
                for n in (0..8).filter(|n| w.strobe(1 << n)) {
                    self.request((GPSR_FIRST + 8 * group + n) as u16, ctx);
                }
            }
            Reg::Source(i) => {
                Guard::Supervisor.check(ctx)?;
                // A write that reaches bits 15:0 makes the node compute ECC. One that does not
                // stores the written ECC, which is how software injects an error.
                if w.mask & 0xFFFF == 0 && w.strobe(ECC) {
                    return Err(Fault::Unsupported("SRC.ECC error injection"));
                }
                if let Some(n) = self.st.nodes.get(i) {
                    self.update(i, n.written(w), ctx);
                }
            }
        }
        Ok(())
    }
}

/// Layout shared by LWSR and LASR: PN, ECC (not modeled) and ID.
const fn icu_word(priority: u8, index: u32) -> u32 {
    priority as u32 | index << 16
}

impl Peripheral for Router {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, _name: &str) -> Option<IrqLine> {
        None
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        // The module has no KRST registers.
        if kind == ResetKind::Module {
            return;
        }
        let keep = match kind {
            ResetKind::PowerOn => 0,
            _ => DEBUG_RESET_NODES,
        };
        for n in self.st.nodes.iter_mut().skip(keep) {
            *n = Node::default();
        }
        self.st.acknowledged.fill(0);
        self.st.accen = Self::accen_reset(self.cfg);
        self.rebuild_queues();
        for cpu in 0..self.cfg.cpus {
            self.present(cpu, ctx);
        }
    }
    fn read(&mut self, offset: u32, width: Width, _ctx: &mut Ctx) -> Result<u32, BusError> {
        self.decode(offset)
            .ok_or(Fault::Denied)
            .and_then(|r| self.value(r))
            .and_then(|v| extract(offset, width, v).ok_or(Fault::Denied))
            .map_err(|f| f.at(offset, width, Access::Read))
    }
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        self.decode(offset)
            .zip(Lanes::new(offset, width, data))
            .ok_or(Fault::Denied)
            .and_then(|(r, w)| self.store(r, w, ctx))
            .map_err(|f| f.at(offset, width, Access::Write))
    }
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        let value = self.value(self.decode(offset)?).ok()?;
        extract(offset, width, value)
    }
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }
    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::{Modeled, Partial, Unsupported};
        [
            (
                "SRC service request nodes",
                Modeled,
                "TC37x appendix 16.4. A trigger sets SRR also while SRE is 0: family manual not available locally",
            ),
            (
                "INT arbitration",
                Modeled,
                "Priority order from TC37x appendix 16.4. Equal priorities go to the lowest SRN index: family manual not available locally. No arbitration delay",
            ),
            (
                "INT requests to the DMA",
                Modeled,
                "SRPN is the channel. SRR clears at once, so IOV of these nodes is never set; the DMA reports lost requests in TSR.TRL",
            ),
            (
                "INT_SRBx software broadcast",
                Modeled,
                "Sets SRR of SRC_GPSRxy, without SWS",
            ),
            (
                "SRC nodes at reserved offsets",
                Partial,
                "All nodes of the device exist, also those without a module behind them",
            ),
            (
                "INT_ACCEN access protection",
                Partial,
                "Stored, not enforced: master tags are not modeled",
            ),
            (
                "SRC.ECC and INT_ECRx",
                Partial,
                "The ECC algorithm is not in a local source. ECC reads 0, no ECC error occurs, error injection is unsupported",
            ),
            (
                "INT_ID and OTGM registers",
                Unsupported,
                "No local value for INT_ID. The OTGM serves on-chip trace",
            ),
        ]
        .map(|(feature, status, note)| Capability {
            feature: feature.into(),
            status,
            note: note.into(),
        })
        .into()
    }
    fn save(&self) -> Vec<u8> {
        // Plain vectors of integers always encode.
        postcard::to_stdvec(&self.st).unwrap_or_default()
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        let st: State = postcard::from_bytes(state).map_err(|e| StateError(e.to_string()))?;
        let same = st.nodes.len() == self.st.nodes.len()
            && st.acknowledged.len() == self.st.acknowledged.len()
            && st.presented.len() == self.st.presented.len()
            && st.accen.len() == self.st.accen.len();
        if !same {
            return Err(StateError("interrupt router of another device".into()));
        }
        self.st = st;
        self.rebuild_queues();
        Ok(())
    }
}
