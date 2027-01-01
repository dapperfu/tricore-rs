//! The address map of a device: memories with their aliases, modules and CPU registers.
use crate::modules::Module;
use crate::wiring::ModuleId;
use periph_flash::flash::Technology;
use sim_definition::{Device, MemoryKind};
use tricore_memory::Memory;

/// What an address belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// Number in `Map::memories`.
    Memory(usize),
    Module(ModuleId),
    /// Register block of a CPU.
    Cpu(usize),
    /// In the definition, but without a model. Number in `Map::absent`.
    Absent(usize),
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Region {
    pub start: u32,
    size: u32,
    pub target: Target,
    /// Start at the non-cached address.
    base: u32,
}

impl Region {
    #[inline]
    pub fn contains(&self, addr: u32) -> bool {
        addr.wrapping_sub(self.start) < self.size
    }
    #[inline]
    pub fn offset(&self, addr: u32) -> u32 {
        addr.wrapping_sub(self.start)
    }
    /// The address in the view that the memories use.
    #[inline]
    pub fn nominal(&self, addr: u32) -> u32 {
        self.offset(addr).wrapping_add(self.base)
    }
}

/// Start of data flash 0, which also takes the flash commands.
pub(crate) const COMMANDS: u32 = 0xAF00_0000;

pub(crate) struct Map {
    /// By start address, without overlaps.
    regions: Vec<Region>,
    pub memories: Vec<Memory>,
    pub memory_names: Vec<String>,
    pub absent: Vec<String>,
    /// The region of the last data access to each segment, and of the last fetch.
    last: [usize; 17],
}

fn memory(kind: MemoryKind, base: u32, size: u32) -> Option<Memory> {
    use MemoryKind::*;
    let flash = |t: Technology| Some(Memory::flash(base, size, t.page(), t.sector()));
    match kind {
        Dspr | Pspr | Dlmu | Lmu | Dam | Emem | Standby => Some(Memory::sram(base, size)),
        Pflash => flash(Technology::Program),
        Dflash | Ucb => flash(Technology::Data),
        Dcache | Dtag | Pcache | Ptag | EraseCounter | ConfigSector | Brom | Olda | Trace
        | External | SpuConfig => None,
    }
}

impl Map {
    pub fn new(device: &Device, modules: &[Module]) -> Self {
        let mut map = Map {
            regions: Vec::new(),
            memories: Vec::new(),
            memory_names: Vec::new(),
            absent: Vec::new(),
            last: [0; 17],
        };
        for m in &device.silicon.memory {
            let target = match memory(m.kind, m.base, m.size) {
                Some(memory) => {
                    map.memories.push(memory);
                    map.memory_names.push(m.name.clone());
                    Target::Memory(map.memories.len() - 1)
                }
                None => map.without_model(&m.name),
            };
            let region = |start| Region {
                start,
                size: m.size,
                target,
                base: m.base,
            };
            map.regions.extend(m.bases().map(region));
        }
        for (id, m) in modules.iter().enumerate() {
            map.regions.push(Region {
                start: m.base,
                size: m.size,
                target: Target::Module(id),
                base: m.base,
            });
        }
        for p in &device.silicon.peripheral {
            if map.regions.iter().any(|r| r.contains(p.base)) {
                continue;
            }
            let cpu = device.silicon.cpu.iter().position(|c| c.name == p.name);
            let target = match cpu {
                Some(cpu) => Target::Cpu(cpu),
                None => map.without_model(&p.name),
            };
            map.regions.push(Region {
                start: p.base,
                size: p.size,
                target,
                base: p.base,
            });
        }
        map.regions.sort_by_key(|r| r.start);
        map
    }

    fn without_model(&mut self, name: &str) -> Target {
        self.absent.push(name.into());
        Target::Absent(self.absent.len() - 1)
    }

    pub fn find(&self, addr: u32) -> Option<Region> {
        let after = self.regions.partition_point(|r| r.start <= addr);
        let region = self.regions[..after].last()?;
        region.contains(addr).then_some(*region)
    }

    /// Like `find`. Most accesses go where the last one of the same kind went.
    #[inline]
    pub fn locate(&mut self, addr: u32, fetch: bool) -> Option<Region> {
        let last = &mut self.last[if fetch { 16 } else { (addr >> 28) as usize }];
        let region = self.regions[*last];
        if region.contains(addr) {
            return Some(region);
        }
        let after = self.regions.partition_point(|r| r.start <= addr);
        let found = after.checked_sub(1)?;
        let region = self.regions[found];
        if !region.contains(addr) {
            return None;
        }
        *last = found;
        Some(region)
    }

    /// Purpose: Find the memory of an address where the last access to this segment went, and the
    /// address in its view.
    /// Requirements: None
    /// Plans: 40@plans/20270101_152202_faster-cpu-execution.md
    #[inline]
    pub fn near(&mut self, addr: u32) -> Option<(&mut Memory, u32)> {
        let region = &self.regions[self.last[(addr >> 28) as usize]];
        match region.target {
            Target::Memory(n) if region.contains(addr) => {
                Some((&mut self.memories[n], region.nominal(addr)))
            }
            _ => None,
        }
    }

    pub fn memory_mut(&mut self, name: &str) -> Option<&mut Memory> {
        let n = self.memory_names.iter().position(|m| m == name)?;
        self.memories.get_mut(n)
    }
}
