//! What the device knows about each CPU beside its core: memories and time.
use serde::{Deserialize, Serialize};
use sim_definition::{Cpu, Device, MemoryKind};
use sim_kernel::{SimTime, TickClock};
use tricore_core::{Core, CoreConfig, Window};
use tricore_memory::MasterId;

/// The local time of a CPU.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct CpuTime {
    pub clock: Option<TickClock>,
    /// The cycle of the next instruction.
    pub tick: u64,
    /// Time of the next instruction. `MAX` while the CPU does not run.
    pub next: SimTime,
    /// Idle mode of the SCU.
    pub asleep: bool,
    pub instructions: u64,
}

impl Default for CpuTime {
    fn default() -> Self {
        CpuTime {
            clock: None,
            tick: 0,
            next: SimTime::MAX,
            asleep: false,
            instructions: 0,
        }
    }
}

impl CpuTime {
    /// The first cycle that does not start before `time`.
    pub fn tick_at(clock: &TickClock, time: SimTime) -> u64 {
        let tick = clock.ticks_at(time);
        match clock.edge(tick) {
            Ok(edge) if edge < time => tick + 1,
            _ => tick,
        }
    }
    pub fn edge(&self) -> SimTime {
        let edge = self.clock.and_then(|c| c.edge(self.tick).ok());
        edge.unwrap_or(SimTime::MAX)
    }
}

/// The scratchpads behind the local addresses of a CPU.
#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
    dspr: u32,
    pspr: u32,
}

impl View {
    /// The address on the bus. Cached addresses become non-cached ones.
    pub fn global(&self, addr: u32) -> u32 {
        match addr >> 28 {
            0xD => self.dspr + (addr & 0x0FFF_FFFF),
            0xC => self.pspr + (addr & 0x0FFF_FFFF),
            _ => crate::debug::uncached(addr),
        }
    }
}

fn config(device: &Device, n: usize, cpu: &Cpu) -> Result<CoreConfig, String> {
    let owned = |kind| {
        let mut memories = device.silicon.memory.iter();
        memories.find(|m| m.kind == kind && m.owner.as_deref() == Some(&cpu.name))
    };
    let missing = || format!("the definition of {} lacks a scratchpad", cpu.name);
    let dspr = owned(MemoryKind::Dspr).ok_or_else(missing)?;
    let pspr = owned(MemoryKind::Pspr).ok_or_else(missing)?;
    let dlmu = owned(MemoryKind::Dlmu).map(|m| Window::new(m.base, m.size));
    let flash = device.memory(&format!("PF{n}"));
    let flash = flash.map(|m| Window::new(m.base, m.size));
    Ok(CoreConfig {
        core_id: cpu.core_id as u8,
        dspr_base: dspr.base,
        dspr_size: dspr.size,
        pspr_base: pspr.base,
        pspr_size: pspr.size,
        dlmu: dlmu.unwrap_or_default(),
        flash: flash.unwrap_or_default(),
        dcache_size: cpu.dcache,
        pcache_size: cpu.pcache,
        boot_halt: n != 0,
        cpu_id: None,
        customer_id: 0,
        master: MasterId(n as u8),
    })
}

/// All CPUs of a device, with CPU0 ready to start.
pub(crate) fn build(device: &Device) -> Result<(Vec<Core>, Vec<View>), String> {
    let cpus = device.silicon.cpu.iter().enumerate();
    let configs = cpus
        .map(|(n, cpu)| config(device, n, cpu))
        .collect::<Result<Vec<_>, _>>()?;
    let views = configs.iter().map(|c| View {
        dspr: c.dspr_base,
        pspr: c.pspr_base,
    });
    let views = views.collect();
    Ok((configs.into_iter().map(Core::new).collect(), views))
}
