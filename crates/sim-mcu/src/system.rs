//! Everything of a device except its CPUs, and the effects that the models ask for.
use crate::bus::{Port as Master, dma_attrs};
use crate::cpu::{CpuTime, View};
use crate::map::{COMMANDS, Map, Region, Target};
use crate::modules::{Model, Module};
use crate::routes::{Routes, Sink, Source};
use crate::wiring::{ModuleId, Wiring, signal};
use periph_flash::flash::{ARRAY_CHANNEL, ArrayRequest, DataError};
use periph_flash::mtu::Mtu;
use periph_irq::{Dma, Router};
use periph_system::signal::{scu_sink, scu_source};
use serde::{Deserialize, Serialize};
use sim_kernel::{EventKey, Phase, Rate, Scheduler, SimTime, TickClock};
use sim_nets::{Logic, NetId, NetState, Node};
use sim_pads::{Fabric, FabricUpdate, PadEvent, PadId};
use sim_periph::{Clock, Ctx, Effect, IrqLine, Port, Requester, ResetKind, Token};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, VecDeque};
use tricore_core::Core;
use tricore_memory::{Access, Bus, BusErrorKind, Width};

/// Effects that may follow from one event or instruction. More means an endless loop.
const SETTLE_LIMIT: usize = 200_000;
const QUEUE_LIMIT: usize = 100_000;
const ZERO_TIME_LIMIT: u64 = 100_000;

/// A timed event of the device.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) enum Event {
    Module { id: ModuleId, token: Token },
    Pad(PadId),
}

/// Something for the observer.
pub(crate) enum Notice {
    Pad(PadId, PadEvent),
    Net(NetId, NetState),
    Reset(String),
}

/// What the watchdogs let the masters write.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Protection {
    pub cpus: Vec<bool>,
    pub safety: bool,
}

/// The modules with a role beyond their registers.
#[derive(Clone, Copy, Default)]
pub(crate) struct Ids {
    pub scu: Option<ModuleId>,
    pub router: Option<ModuleId>,
    pub dma: Option<ModuleId>,
    pub dmu: Option<ModuleId>,
    pub mtu: Option<ModuleId>,
    pub sbcu: Option<ModuleId>,
    pub smu: Option<ModuleId>,
    pub p33: Option<ModuleId>,
}

impl Ids {
    fn of(modules: &[Module]) -> Self {
        let find = |name| modules.iter().position(|m| m.name == name);
        Ids {
            scu: find("SCU"),
            router: find("INT"),
            dma: find("DMA"),
            dmu: find("DMU"),
            mtu: find("MTU"),
            sbcu: find("SBCU"),
            smu: find("SMU"),
            p33: find("P33"),
        }
    }
}

pub(crate) struct System {
    pub now: SimTime,
    pub map: Map,
    pub modules: Vec<Module>,
    pub ids: Ids,
    pub wiring: Wiring,
    pub routes: Routes,
    pub fabric: Fabric,
    pub scheduler: Scheduler<Event>,
    pub tokens: BTreeMap<(ModuleId, Token), EventKey>,
    pub queue: VecDeque<(ModuleId, Effect)>,
    /// An empty list for the effects of the next call.
    pub spare: Vec<Effect>,
    pub notices: Vec<(SimTime, Notice)>,
    pub clocks: BTreeMap<Clock, Option<Rate>>,
    pub protection: Protection,
    pub cpus: Vec<CpuTime>,
    pub views: Vec<View>,
    /// A reset that waits until all other effects are applied.
    pub reset: Option<(ResetKind, String)>,
    /// An error that the next run reports.
    pub failure: Option<String>,
    /// The PORST pin is low.
    pub held: bool,
    pub flash_busy: bool,
    /// A master wrote a register of another CPU, which can start it.
    pub cores_touched: bool,
    pub allow_unsupported: bool,
    pub unsupported: BTreeMap<String, u64>,
}

impl System {
    pub fn new(
        map: Map,
        modules: Vec<Module>,
        routes: Routes,
        (fabric, wiring): (Fabric, Wiring),
        views: Vec<View>,
        allow_unsupported: bool,
    ) -> Self {
        System {
            now: SimTime::ZERO,
            map,
            ids: Ids::of(&modules),
            modules,
            wiring,
            routes,
            fabric,
            scheduler: Scheduler::new(QUEUE_LIMIT, ZERO_TIME_LIMIT),
            tokens: BTreeMap::new(),
            queue: VecDeque::new(),
            spare: Vec::new(),
            notices: Vec::new(),
            clocks: BTreeMap::new(),
            protection: Protection {
                cpus: vec![false; views.len()],
                safety: false,
            },
            cpus: vec![CpuTime::default(); views.len()],
            views,
            reset: None,
            failure: None,
            held: false,
            flash_busy: false,
            cores_touched: false,
            allow_unsupported,
            unsupported: BTreeMap::new(),
        }
    }

    #[inline]
    pub fn collect(&mut self, id: ModuleId, ctx: Ctx) {
        if Some(id) == self.ids.dmu {
            self.update_flash_state();
        }
        let mut effects = ctx.into_effects();
        if !effects.is_empty() {
            self.queue.extend(effects.drain(..).map(|e| (id, e)));
        }
        self.spare = effects;
    }

    /// Calls a model outside of a register access.
    pub fn call(&mut self, id: ModuleId, f: impl FnOnce(&mut Model, &mut Ctx)) {
        let spare = std::mem::take(&mut self.spare);
        let mut ctx = Ctx::with_buffer(self.now, Requester::OPEN, spare);
        if let Some(module) = self.modules.get_mut(id) {
            f(&mut module.model, &mut ctx);
        }
        self.collect(id, ctx);
    }

    fn router(&mut self, f: impl FnOnce(&mut Router, &mut Ctx)) {
        if let Some(id) = self.ids.router {
            self.call(id, |model, ctx| {
                if let Model::Router(router) = model {
                    f(router, ctx);
                }
            });
        }
    }
    fn dma(&mut self, f: impl FnOnce(&mut Dma, &mut Ctx)) {
        if let Some(id) = self.ids.dma {
            self.call(id, |model, ctx| {
                if let Model::Dma(dma) = model {
                    f(dma, ctx);
                }
            });
        }
    }

    /// The CPU took an interrupt. The router withdraws the request and offers the next one.
    pub fn acknowledge(&mut self, cpu: usize, priority: u8) {
        self.router(|router, ctx| {
            router.acknowledge(cpu as u8, priority, ctx);
        });
    }

    pub fn count_unsupported(&mut self, what: String) {
        *self.unsupported.entry(what).or_insert(0) += 1;
    }

    pub fn absent(&self, n: usize, offset: u32) -> BusErrorKind {
        BusErrorKind::Unsupported {
            what: format!("{}+0x{offset:X} has no model", self.map.absent[n]),
        }
    }

    /// Whether the flash bank at this address serves reads.
    #[cold]
    pub fn readable(&self, addr: u32) -> bool {
        match self.ids.dmu.map(|id| &self.modules[id].model) {
            Some(Model::Dmu(dmu)) => dmu.readable(addr),
            _ => true,
        }
    }

    /// Purpose: Give the content of damaged cells when the software has turned off their trap.
    /// Rationale: HF_ECCC.TRAPDIS = 3 turns it off and 0 turns it on, as in
    /// iLLD_TC375_ADS_Flash_ECC_Error_Injection. HF_ECCS records the error in both cases.
    /// Constraints: HF_ECCC is for data flash 0 alone. `None` means that the read fails.
    /// Requirements: None
    /// Plans: None
    /// Reference: iLLD TC3xx, IfxDmu_regdef.h, Ifx_DMU_HF_ECCC_Bits
    #[cold]
    pub fn damaged_data(&mut self, memory: usize, addr: u32, width: Width) -> Option<u64> {
        let memory = &self.map.memories[memory];
        if memory.base() != COMMANDS {
            return None;
        }
        let Model::Dmu(dmu) = &mut self.modules[self.ids.dmu?].model else {
            return None;
        };
        if dmu.data_error(DataError::Multiple) {
            return None;
        }
        memory.peek(addr, width)
    }

    pub fn peek(&self, addr: u32, width: Width) -> Option<u64> {
        let region: Region = self.map.find(addr)?;
        match region.target {
            Target::Memory(n) => self.map.memories[n].peek(region.nominal(addr), width),
            Target::Module(id) => {
                let model = self.modules[id].model.get();
                model.peek(region.offset(addr), width).map(u64::from)
            }
            Target::Cpu(_) | Target::Absent(_) => None,
        }
    }

    /// Purpose: Apply all effects that wait, and the effects that follow from them.
    /// Rationale: A queue keeps the order of causes and never calls a model from inside another.
    /// Constraints: The number of effects is bounded, so a loop of signals ends with an error.
    /// Requirements: None
    /// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
    pub fn settle(&mut self, cores: &mut [Core]) -> Result<(), String> {
        for _ in 0..SETTLE_LIMIT {
            let Some((id, effect)) = self.queue.pop_front() else {
                return Ok(());
            };
            self.apply(id, effect, cores)?;
        }
        Err(format!(
            "the internal signals do not settle at {}",
            self.now
        ))
    }

    fn apply(&mut self, id: ModuleId, effect: Effect, cores: &mut [Core]) -> Result<(), String> {
        match effect {
            Effect::Schedule { at, token } => {
                let timer = self.tokens.entry((id, token));
                if let Entry::Occupied(old) = &timer {
                    self.scheduler.cancel(*old.get());
                }
                let at = at.max(self.now);
                let event = Event::Module { id, token };
                let key = self.scheduler.schedule(at, Phase::Device, event);
                match (key, timer) {
                    (Ok(key), Entry::Occupied(mut old)) => {
                        old.insert(key);
                    }
                    (Ok(key), Entry::Vacant(free)) => {
                        free.insert(key);
                    }
                    (Err(e), timer) => {
                        if let Entry::Occupied(old) = timer {
                            old.remove();
                        }
                        return Err(e.to_string());
                    }
                }
            }
            Effect::Cancel { token } => self.cancel(id, token),
            Effect::Output { port, drive } => self.output(id, port, drive)?,
            Effect::Service { line } => self.service(id, line),
            Effect::ConfigurePad { pin, config } => {
                if let Some(pad) = self.wiring.pins.get(&(id, pin)) {
                    let bank = self.wiring.bank;
                    let update = self.fabric.configure(self.now, bank, *pad, config);
                    self.deliver(update.map_err(|e| e.to_string())?)?;
                }
            }
            Effect::Endinit { cpu: None, open } => {
                self.protection.safety = open;
                cores
                    .iter_mut()
                    .for_each(|c| c.set_safety_endinit_open(open));
            }
            Effect::Endinit { cpu: Some(n), open } => {
                if let Some(core) = cores.get_mut(usize::from(n)) {
                    self.protection.cpus[usize::from(n)] = open;
                    core.set_endinit_open(open);
                }
            }
            Effect::CpuControl { cpu, halted, start } => {
                if let Some(core) = cores.get_mut(usize::from(cpu)) {
                    if let Some(pc) = start {
                        core.regs_mut().pc = pc;
                    }
                    if halted {
                        core.halt();
                    } else {
                        core.resume();
                    }
                }
            }
            Effect::Pending { cpu, priority } => {
                if let Some(core) = cores.get_mut(usize::from(cpu)) {
                    core.set_pending(priority);
                }
            }
            Effect::BusRead {
                id: move_id,
                addr,
                width,
            } => self.dma_move(move_id, addr, width, None, cores),
            Effect::BusWrite {
                id: move_id,
                addr,
                width,
                data,
            } => self.dma_move(move_id, addr, width, Some(data), cores),
            Effect::Trigger { source, level } => self.trigger(id, source, level, cores),
            Effect::RequestReset { .. } if self.held => {}
            Effect::RequestReset { kind, reason } => {
                self.reset.get_or_insert((kind, reason));
            }
            Effect::ClockOutput { clock, rate } => self.clock(clock, rate),
            Effect::Frame { channel, bytes } => self.frame(id, channel, &bytes, cores)?,
            Effect::Unsupported { what } => {
                let what = format!("{}: {what}", self.modules[id].name);
                if !self.allow_unsupported {
                    return Err(what);
                }
                self.count_unsupported(what);
            }
        }
        Ok(())
    }

    fn cancel(&mut self, id: ModuleId, token: Token) {
        if let Some(key) = self.tokens.remove(&(id, token)) {
            self.scheduler.cancel(key);
        }
    }

    fn output(&mut self, id: ModuleId, port: Port, drive: sim_nets::Drive) -> Result<(), String> {
        if Some(id) == self.ids.smu
            && let Some(p33) = self.ids.p33
        {
            // The SMU takes its pins from the port while it drives them.
            let on = drive != sim_nets::Drive::Released;
            self.call(p33, |m, ctx| {
                m.get_mut().trigger(periph_port::sink::SMU_OUTPUT, on, ctx);
            });
        }
        if let Some(level) = level_of(drive) {
            self.route(id, Source::Output(port), level);
        }
        let bank = self.wiring.bank;
        let update = self
            .fabric
            .set_signal(self.now, bank, signal((id, port)), drive);
        self.deliver(update.map_err(|e| e.to_string())?)
    }

    fn service(&mut self, id: ModuleId, line: IrqLine) {
        if let Some(&index) = self.wiring.requests.get(&(id, line)) {
            self.router(|router, ctx| router.request(index, ctx));
        }
        for level in [true, false] {
            self.route(id, Source::Request(line), level);
        }
    }

    /// Passes an internal signal on to its receivers.
    fn route(&mut self, id: ModuleId, source: Source, level: bool) {
        let count = self.routes.get(&(id, source)).map_or(0, Vec::len);
        for n in 0..count {
            let (to, sink) = self.routes[&(id, source)][n];
            self.call(to, |model, ctx| match sink {
                Sink::Trigger(sink) => model.get_mut().trigger(sink, level, ctx),
                Sink::Input(port) => model.get_mut().input(port, Logic::from_bool(level), ctx),
            });
        }
    }

    fn trigger(&mut self, id: ModuleId, source: u16, level: bool, cores: &mut [Core]) {
        if Some(id) == self.ids.router {
            return self.dma(|dma, ctx| sim_periph::Peripheral::trigger(dma, source, level, ctx));
        }
        if Some(id) == self.ids.scu {
            let cpu = usize::from(source & 0xF) % 8;
            match source & !7 {
                scu_source::NMI => {
                    if let (true, Some(core)) = (level, cores.get_mut(cpu)) {
                        core.raise_nmi();
                    }
                    return;
                }
                scu_source::IDLE => {
                    if let Some(time) = self.cpus.get_mut(cpu) {
                        time.asleep = level;
                    }
                    return;
                }
                _ => {}
            }
        }
        self.route(id, Source::Trigger(source), level);
    }

    /// Ends the idle mode of a CPU that has something to do.
    pub fn wake(&mut self, cpu: usize) {
        self.cpus[cpu].asleep = false;
        if let Some(scu) = self.ids.scu {
            self.call(scu, |model, ctx| {
                let sink = scu_sink::WAKE + cpu as u16;
                model.get_mut().trigger(sink, true, ctx);
            });
        }
    }

    fn clock(&mut self, clock: Clock, rate: Option<Rate>) {
        if self.clocks.insert(clock, rate) == Some(rate) {
            return;
        }
        if let Clock::Cpu(n) = clock
            && let Some(cpu) = self.cpus.get_mut(usize::from(n))
        {
            // The next instruction keeps its place in time.
            let next = match cpu.edge() {
                SimTime::MAX => self.now,
                edge => edge.max(self.now),
            };
            cpu.clock = rate.map(|rate| TickClock::new(self.now, rate));
            cpu.tick = cpu.clock.map_or(0, |c| CpuTime::tick_at(&c, next));
        }
        for id in 0..self.modules.len() {
            if self.modules[id].model.get().clocks().contains(&clock) {
                self.call(id, |model, ctx| {
                    model.get_mut().clock_changed(clock, rate, ctx);
                });
            }
        }
    }

    fn dma_move(
        &mut self,
        id: u32,
        addr: u32,
        width: Width,
        data: Option<u64>,
        cores: &mut [Core],
    ) {
        let mut owner = (0, false);
        self.dma(|dma, _| owner = dma.bus_master(id));
        let attrs = dma_attrs(owner.0, owner.1);
        let mut master = Master {
            system: self,
            before: cores,
            after: &mut [],
            cpu: None,
            watches: &[],
            watched: None,
        };
        let result = match data {
            Some(data) => master.write(addr, width, data, attrs),
            None => master.read(addr, width, Access::Read, attrs),
        };
        if let Err(error) = &result
            && let BusErrorKind::Unsupported { .. } = error.kind
            && let Some(dma) = self.ids.dma
        {
            let what = error.to_string();
            self.queue.push_back((dma, Effect::Unsupported { what }));
        }
        let result = result.map(|r| r.data);
        self.dma(|dma, ctx| sim_periph::Peripheral::bus_complete(dma, id, result, ctx));
    }

    fn frame(
        &mut self,
        id: ModuleId,
        channel: u16,
        bytes: &[u8],
        cores: &mut [Core],
    ) -> Result<(), String> {
        if Some(id) == self.ids.dmu && channel == ARRAY_CHANNEL {
            self.flash_operation(id, bytes, cores);
            return Ok(());
        }
        if Some(id) == self.ids.mtu && channel == Mtu::CLEAR_CHANNEL {
            return self.clear_memory(bytes.first().copied().unwrap_or(0), cores);
        }
        Err(format!(
            "{}: a frame without a receiver",
            self.modules[id].name
        ))
    }

    /// Applies a program or erase operation to the memory and reports the end to the DMU.
    fn flash_operation(&mut self, dmu: ModuleId, bytes: &[u8], cores: &mut [Core]) {
        let Some(request) = ArrayRequest::decode(bytes) else {
            return;
        };
        let Some(region) = self.map.find(request.addr()) else {
            return;
        };
        let Target::Memory(n) = region.target else {
            return;
        };
        let reply = request.apply(&mut self.map.memories[n]);
        // Most code runs from flash, so this also forgets code outside the changed range.
        let memory = &self.map.memories[n];
        for core in cores {
            core.code_written(memory.base(), memory.size());
        }
        if !matches!(request, ArrayRequest::Spoil { .. }) {
            self.call(dmu, |model, ctx| {
                model.get_mut().frame(ARRAY_CHANNEL, &reply.encode(), ctx);
            });
        }
    }

    /// The fill of a memory test controller. Controllers 0 to 29 are five for each CPU.
    ///
    /// Reference: iLLD TC3xx, IfxMtu_cfg_TC39xB.h, IfxMtu_MbistSel
    fn clear_memory(&mut self, controller: u8, cores: &mut [Core]) -> Result<(), String> {
        let (cpu, part) = (controller / 5, controller % 5);
        let name = match controller {
            0..=29 => match part {
                0 => format!("CPU{cpu}_DSPR"),
                2 => format!("CPU{cpu}_PSPR"),
                4 => format!("CPU{cpu}_DLMU"),
                // The tags of the caches, which have no model and no content.
                _ => return Ok(()),
            },
            30..=32 => format!("LMU{}_RAM", controller - 30),
            38 | 39 => format!("DAM{}_RAM", controller - 38),
            _ => String::new(),
        };
        // Two controllers share the DSPR of CPU0 and CPU1. Where the border lies is not known.
        let big = matches!(controller, 0 | 5 | 34 | 35);
        let memory = self.map.memory_mut(&name).filter(|_| !big);
        let Some(memory) = memory else {
            return Err(format!(
                "MTU: filling the memory of test controller {controller}"
            ));
        };
        let (base, size) = (memory.base(), memory.size());
        let zeros = vec![0; size as usize];
        memory.load(base, &zeros).map_err(|e| e.to_string())?;
        for core in cores {
            core.code_written(base, size);
        }
        Ok(())
    }

    /// Takes the consequences of a change of pads or nets to the modules and the observer.
    pub fn deliver(&mut self, update: FabricUpdate) -> Result<(), String> {
        for change in update.changes {
            if let Node::Net(net) = change.node {
                self.notices
                    .push((self.now, Notice::Net(net, change.after)));
            }
        }
        for (bank, event) in update.pads {
            if bank != self.wiring.bank {
                continue;
            }
            match event {
                PadEvent::Level { pad, level } => self.pad_level(pad, level),
                PadEvent::Analog { pad, microvolts } => {
                    for n in 0..self.wiring.analog[pad.index()].len() {
                        let (id, port) = self.wiring.analog[pad.index()][n];
                        self.call(id, |model, ctx| {
                            model.get_mut().analog_input(port, microvolts, ctx);
                        });
                    }
                }
                PadEvent::Wake { pad, at } => {
                    let at = at.max(self.now);
                    let key = self.scheduler.schedule(at, Phase::Net, Event::Pad(pad));
                    key.map_err(|e| e.to_string())?;
                }
                _ => {}
            }
            if let Some(pad) = pad_of(&event) {
                self.notices.push((self.now, Notice::Pad(pad, event)));
            }
        }
        Ok(())
    }

    fn pad_level(&mut self, pad: PadId, level: Logic) {
        if Some(pad) == self.wiring.porst {
            let was_held = std::mem::replace(&mut self.held, level == Logic::Low);
            // The second reset undoes what the modules did in the meantime.
            let reason = match (was_held, self.held) {
                (_, true) => "PORST pin",
                (true, false) => "PORST pin released",
                (false, false) => return,
            };
            self.reset = Some((ResetKind::PowerOn, reason.into()));
            return;
        }
        for n in 0..self.wiring.digital[pad.index()].len() {
            let (id, port) = self.wiring.digital[pad.index()][n];
            self.call(id, |model, ctx| model.get_mut().input(port, level, ctx));
        }
    }

    /// Runs the next timed event, which is due now.
    pub fn event(&mut self) -> Result<(), String> {
        let due = self.scheduler.pop_due(self.now);
        match due.map_err(|e| e.to_string())? {
            Some((_, Event::Module { id, token })) => {
                self.tokens.remove(&(id, token));
                self.call(id, |model, ctx| model.get_mut().event(token, ctx));
            }
            Some((_, Event::Pad(pad))) => {
                let update = self.fabric.wake(self.now, self.wiring.bank, pad);
                self.deliver(update.map_err(|e| e.to_string())?)?;
            }
            None => {}
        }
        Ok(())
    }

    /// Resets all modules. The effects wait in the queue.
    pub fn reset_modules(&mut self, kind: ResetKind) {
        // The SCU comes first, because the others need its clocks.
        let scu = self.ids.scu;
        let others = (0..self.modules.len()).filter(|id| Some(*id) != scu);
        for id in scu.into_iter().chain(others).collect::<Vec<_>>() {
            self.call(id, |model, ctx| model.get_mut().reset(kind, ctx));
        }
    }

    pub fn update_flash_state(&mut self) {
        let Some(Model::Dmu(dmu)) = self.ids.dmu.map(|id| &self.modules[id].model) else {
            return;
        };
        self.flash_busy = self
            .map
            .memories
            .iter()
            .any(|m| m.kind() != tricore_memory::MemoryKind::Sram && !dmu.readable(m.base()));
    }
}

fn level_of(drive: sim_nets::Drive) -> Option<bool> {
    use sim_nets::{Drive, Level};
    match drive {
        Drive::Active {
            level: Level::High, ..
        } => Some(true),
        Drive::Active {
            level: Level::Low, ..
        } => Some(false),
        _ => None,
    }
}

/// The pad of an event that an observer wants to see.
fn pad_of(event: &PadEvent) -> Option<PadId> {
    use sim_pads::Selector;
    match *event {
        PadEvent::Drive { pad, .. }
        | PadEvent::Level { pad, .. }
        | PadEvent::Analog { pad, .. }
        | PadEvent::Unresolved { pad, .. }
        | PadEvent::ReservedSelect {
            selector: Selector::Pad(pad),
            ..
        } => Some(pad),
        _ => None,
    }
}
