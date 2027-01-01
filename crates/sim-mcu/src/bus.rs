//! The bus as a master sees it.
use crate::debug::Watch;
use crate::map::{COMMANDS, Target};
use crate::modules::Model;
use crate::system::System;
use crate::wiring::ModuleId;
use periph_flash::sbcu::BusFault;
use sim_kernel::TickClock;
use sim_periph::{Ctx, Requester};
use tricore_core::{Core, Paced};
use tricore_memory::{
    Access, Attrs, Bus, BusError, BusErrorKind, BusResponse, MasterId, MemoryKind, Width,
};

/// Masters from here on are the resource partitions of the DMA.
pub(crate) const DMA_MASTER: u8 = 8;

/// The CPU that owns the bus for some instructions.
#[derive(Clone, Copy)]
pub(crate) struct Cpu {
    pub index: usize,
    pub clock: TickClock,
    /// The cycle of the running instruction, and of the first one of this call of the core.
    pub tick: u64,
    pub start: u64,
}

/// One master on the bus. `before` and `after` are all CPUs except the one that is the master.
pub(crate) struct Port<'a> {
    pub system: &'a mut System,
    pub before: &'a mut [Core],
    pub after: &'a mut [Core],
    pub cpu: Option<Cpu>,
    pub watches: &'a [Watch],
    /// The first watched access since the last look.
    pub watched: Option<(u32, bool)>,
}

fn failed(addr: u32, access: Access, width: Width, kind: BusErrorKind) -> BusError {
    BusError {
        addr,
        access,
        width,
        kind,
    }
}

/// Registers are 32 bits wide, so a doubleword is two accesses.
fn halves(width: Width) -> (Width, bool) {
    match width {
        Width::Double => (Width::Word, true),
        other => (other, false),
    }
}

impl Port<'_> {
    fn core(&mut self, n: usize) -> Option<&mut Core> {
        let first = self.before.len();
        match self.cpu {
            _ if n < first => self.before.get_mut(n),
            // The CPU serves its own registers.
            Some(_) => self.after.get_mut(n.checked_sub(first + 1)?),
            None => None,
        }
    }

    fn requester(&self, attrs: Attrs) -> Requester {
        let protection = &self.system.protection;
        Requester {
            master: attrs.master,
            supervisor: attrs.supervisor,
            endinit_open: self.cpu.is_some_and(|c| protection.cpus[c.index]),
            safety_open: protection.safety,
        }
    }

    /// Time of an access to a module. A timer shows the local time of the CPU. All others see
    /// the accesses of all masters in ascending order.
    fn context(&mut self, id: ModuleId, attrs: Attrs) -> Ctx {
        let requester = self.requester(attrs);
        let local = self.cpu.and_then(|c| c.clock.edge(c.tick).ok());
        let now = match local {
            Some(local) if self.system.modules[id].kind == "STM" => local,
            Some(local) => {
                self.system.now = self.system.now.max(local);
                self.system.now
            }
            None => self.system.now,
        };
        Ctx::with_buffer(now, requester, std::mem::take(&mut self.system.spare))
    }

    fn read_module(
        &mut self,
        id: ModuleId,
        offset: u32,
        width: Width,
        attrs: Attrs,
    ) -> Result<u64, BusError> {
        let mut ctx = self.context(id, attrs);
        let model = self.system.modules[id].model.get_mut();
        let (part, pair) = halves(width);
        let mut result = model.read(offset, part, &mut ctx).map(u64::from);
        if pair && let Ok(low) = result {
            let high = model.read(offset + 4, part, &mut ctx);
            result = high.map(|high| low | u64::from(high) << 32);
        }
        self.system.collect(id, ctx);
        result
    }

    fn write_module(
        &mut self,
        id: ModuleId,
        offset: u32,
        width: Width,
        data: u64,
        attrs: Attrs,
    ) -> Result<(), BusError> {
        let mut ctx = self.context(id, attrs);
        let model = self.system.modules[id].model.get_mut();
        let (part, pair) = halves(width);
        let mut result = model.write(offset, part, data as u32, &mut ctx);
        if pair && result.is_ok() {
            result = model.write(offset + 4, part, (data >> 32) as u32, &mut ctx);
        }
        self.system.collect(id, ctx);
        result
    }

    /// A write to data flash 0 is a step of a flash command.
    fn flash_command(
        &mut self,
        offset: u32,
        width: Width,
        data: u64,
        attrs: Attrs,
    ) -> Result<(), BusErrorKind> {
        let Some(id) = self.system.ids.dmu else {
            return Err(BusErrorKind::Denied);
        };
        let mut ctx = self.context(id, attrs);
        let Model::Dmu(dmu) = &mut self.system.modules[id].model else {
            return Err(BusErrorKind::Denied);
        };
        let result = dmu.command(offset, width, data, &mut ctx);
        self.system.collect(id, ctx);
        result.map_err(|e| e.kind)
    }

    fn cpu_read(&mut self, n: usize, offset: u32, width: Width) -> Result<u64, BusErrorKind> {
        let core = self.core(n).ok_or(BusErrorKind::Denied)?;
        let word = |offset: u32| match offset.checked_sub(0x1_0000) {
            Some(offset) => core.read_csfr(offset as u16),
            None => core.read_sfr(offset),
        };
        match width {
            Width::Word => word(offset).map(u64::from),
            Width::Double => Ok(u64::from(word(offset)?) | u64::from(word(offset + 4)?) << 32),
            _ => Err(BusErrorKind::Denied),
        }
    }

    fn cpu_write(
        &mut self,
        n: usize,
        offset: u32,
        width: Width,
        data: u64,
    ) -> Result<(), BusErrorKind> {
        self.system.cores_touched = true;
        let core = self.core(n).ok_or(BusErrorKind::Denied)?;
        let mut word = |offset: u32, data: u64| match offset.checked_sub(0x1_0000) {
            Some(offset) => core.write_csfr(offset as u16, data as u32),
            None => core.write_sfr(offset, data as u32),
        };
        match width {
            Width::Word => word(offset, data),
            Width::Double => {
                word(offset, data)?;
                word(offset + 4, data >> 32)
            }
            _ => Err(BusErrorKind::Denied),
        }
    }

    /// Everything that is not a plain memory access.
    #[cold]
    fn refused(
        &mut self,
        error: BusError,
        data: u64,
        attrs: Attrs,
    ) -> Result<BusResponse, BusError> {
        if let BusErrorKind::Unsupported { what } = &error.kind {
            if self.system.allow_unsupported {
                let what = format!("{:?} at 0x{:08X}: {what}", error.access, error.addr);
                self.system.count_unsupported(what);
                return Ok(BusResponse::default());
            }
            return Err(error);
        }
        // The peripheral bus records its faults.
        if matches!(error.addr >> 24, 0xF0..=0xF7)
            && let Some(id) = self.system.ids.sbcu
        {
            let mut ctx = self.context(id, attrs);
            if let Model::Sbcu(sbcu) = &mut self.system.modules[id].model {
                let fault = BusFault {
                    addr: error.addr,
                    data: data as u32,
                    write: error.access == Access::Write,
                    supervisor: attrs.supervisor,
                    tag: attrs.master.0,
                    opcode: match error.width {
                        Width::Byte => 0,
                        Width::Half => 1,
                        Width::Word => 2,
                        Width::Double => 3,
                    },
                    timeout: error.kind == BusErrorKind::Unmapped,
                };
                sbcu.capture(fault, &mut ctx);
            }
            self.system.collect(id, ctx);
        }
        Err(error)
    }

    #[cold]
    fn watch(&mut self, addr: u32, width: Width, write: bool) {
        let config = self.cpu.and_then(|c| self.system.views.get(c.index));
        let hit = self.watches.iter().any(|w| {
            // A local address means the own memory of the CPU.
            let start = match config {
                Some(view) => view.global(w.range.start),
                None => w.range.start,
            };
            let len = w.range.end - w.range.start;
            let addr = crate::debug::uncached(addr);
            let overlaps = addr < start.saturating_add(len) && start < addr + width.bytes();
            overlaps && if write { w.write } else { w.read }
        });
        if hit && self.watched.is_none() {
            self.watched = Some((addr, write));
        }
    }

    fn slow_read(
        &mut self,
        target: Target,
        offset: u32,
        width: Width,
        attrs: Attrs,
    ) -> Result<u64, BusErrorKind> {
        match target {
            Target::Module(id) => self
                .read_module(id, offset, width, attrs)
                .map_err(|e| e.kind),
            Target::Cpu(n) => self.cpu_read(n, offset, width),
            Target::Absent(n) => Err(self.system.absent(n, offset)),
            // Only a busy flash bank comes here.
            Target::Memory(_) => Err(BusErrorKind::Denied),
        }
    }
}

impl Bus for Port<'_> {
    #[inline]
    fn read(
        &mut self,
        addr: u32,
        width: Width,
        access: Access,
        attrs: Attrs,
    ) -> Result<BusResponse, BusError> {
        let fetch = access == Access::Fetch;
        if !self.watches.is_empty() && !fetch {
            self.watch(addr, width, false);
        }
        let Some(region) = self.system.map.locate(addr, fetch) else {
            let error = failed(addr, access, width, BusErrorKind::Unmapped);
            return self.refused(error, 0, attrs);
        };
        if let Target::Memory(n) = region.target {
            let nominal = region.nominal(addr);
            if !self.system.flash_busy || self.system.readable(nominal) {
                let mut result = self.system.map.memories[n].read(nominal, width, access);
                if let Err(error) = &mut result {
                    error.addr = addr;
                }
                return result;
            }
        }
        match self.slow_read(region.target, region.offset(addr), width, attrs) {
            Ok(data) => Ok(BusResponse {
                data,
                wait_states: 0,
            }),
            Err(kind) => self.refused(failed(addr, access, width, kind), 0, attrs),
        }
    }

    #[inline]
    fn write(
        &mut self,
        addr: u32,
        width: Width,
        data: u64,
        attrs: Attrs,
    ) -> Result<BusResponse, BusError> {
        if !self.watches.is_empty() {
            self.watch(addr, width, true);
        }
        let Some(region) = self.system.map.locate(addr, false) else {
            let error = failed(addr, Access::Write, width, BusErrorKind::Unmapped);
            return self.refused(error, data, attrs);
        };
        let offset = region.offset(addr);
        let result = match region.target {
            Target::Memory(n) => {
                let memory = &mut self.system.map.memories[n];
                if memory.kind() == MemoryKind::Sram {
                    let nominal = region.nominal(addr);
                    let result = memory.write(nominal, width, data);
                    for core in self.before.iter_mut().chain(self.after.iter_mut()) {
                        core.code_written(nominal, width.bytes());
                    }
                    return result;
                }
                match memory.base() {
                    COMMANDS => self.flash_command(offset, width, data, attrs),
                    _ => Err(BusErrorKind::Denied),
                }
            }
            Target::Module(id) => self
                .write_module(id, offset, width, data, attrs)
                .map_err(|e| e.kind),
            Target::Cpu(n) => self.cpu_write(n, offset, width, data),
            Target::Absent(n) => Err(self.system.absent(n, offset)),
        };
        match result {
            Ok(()) => Ok(BusResponse::default()),
            Err(kind) => self.refused(failed(addr, Access::Write, width, kind), data, attrs),
        }
    }

    #[inline]
    fn ram_read(&mut self, addr: u32, width: Width) -> Option<u64> {
        if !self.watches.is_empty() || self.system.flash_busy {
            return None;
        }
        let (memory, nominal) = self.system.map.near(addr)?;
        memory.quick_read(nominal, width)
    }
    #[inline]
    fn ram_write(&mut self, addr: u32, width: Width, data: u64) -> bool {
        if !self.watches.is_empty() {
            return false;
        }
        let Some((memory, nominal)) = self.system.map.near(addr) else {
            return false;
        };
        if !memory.quick_write(nominal, width, data) {
            return false;
        }
        for core in self.before.iter_mut().chain(self.after.iter_mut()) {
            core.code_written(nominal, width.bytes());
        }
        true
    }
    fn ram_read_area(&mut self, addr: u32) -> Option<[u8; 64]> {
        if !self.watches.is_empty() || self.system.flash_busy {
            return None;
        }
        let (memory, nominal) = self.system.map.near(addr)?;
        memory.read_area(nominal)
    }
    fn ram_write_area(&mut self, addr: u32, data: &[u8; 64]) -> bool {
        if !self.watches.is_empty() {
            return false;
        }
        let Some((memory, nominal)) = self.system.map.near(addr) else {
            return false;
        };
        if !memory.write_area(nominal, data) {
            return false;
        }
        for core in self.before.iter_mut().chain(self.after.iter_mut()) {
            core.area_written(nominal);
        }
        true
    }

    fn peek(&self, addr: u32, width: Width) -> Option<u64> {
        self.system.peek(addr, width)
    }
}

impl Paced for Port<'_> {
    #[inline(always)]
    fn at(&mut self, n: u64) {
        if let Some(cpu) = &mut self.cpu {
            cpu.tick = cpu.start + n;
        }
    }
    #[inline(always)]
    fn disturbed(&self) -> bool {
        !self.system.queue.is_empty() || self.system.cores_touched || self.watched.is_some()
    }
}

/// The attributes of a DMA move.
pub(crate) fn dma_attrs(partition: u8, supervisor: bool) -> Attrs {
    Attrs {
        master: MasterId(DMA_MASTER + partition),
        supervisor,
        locked: false,
    }
}
