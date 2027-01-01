//! One AURIX device: cores, bus, peripherals and pads.
#![forbid(unsafe_code)]

mod boot;
mod bus;
mod cpu;
mod debug;
mod map;
mod modules;
#[cfg(test)]
mod names;
mod routes;
mod run;
mod state;
mod system;
mod wiring;

pub use debug::{Breakpoints, Observer, Silent, Stop};
use sim_definition::Device;
use sim_kernel::SimTime;
use sim_nets::Drive;
use sim_pads::{DriveReason, Fabric, FabricUpdate, PadId, PadStatus};
use sim_periph::{Capability, CapabilityStatus, ResetKind};
use std::collections::BTreeMap;
use system::System;
use tricore_core::Core;
use tricore_memory::Width;

/// Where CPU0 starts after a reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Boot {
    /// At this address, usually the entry of an ELF file.
    Entry(u32),
    /// Where the first valid boot mode header says.
    #[default]
    Header,
}

#[derive(Clone, Debug)]
pub struct McuOptions {
    /// The package decides which pads have a pin. `None` bonds every pad.
    pub package: Option<String>,
    /// The crystal of the board, if it is not the usual one of the device.
    pub crystal_hz: Option<u64>,
    pub boot: Boot,
    /// Apply the propagation delays of the pads.
    pub pad_delays: bool,
    pub vext_microvolts: i64,
    /// An access without a model reads 0 or is ignored, and is counted, instead of a stop.
    pub allow_unsupported: bool,
}

impl Default for McuOptions {
    fn default() -> Self {
        McuOptions {
            package: None,
            crystal_hz: None,
            boot: Boot::Header,
            pad_delays: false,
            vext_microvolts: 3_300_000,
            allow_unsupported: false,
        }
    }
}

/// One device with its virtual time.
///
/// Purpose: Run firmware on the models of one AURIX TC3xx device.
/// Rationale: The CPUs and everything else are apart, so that a CPU can use the bus while it
/// executes an instruction.
/// Assumptions: All supplies have the voltage `vext_microvolts`, also the EVADC reference.
/// Constraints: A module without a model stops the run on its first access.
/// Requirements: None
/// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
pub struct Mcu {
    device: &'static Device,
    boot: Boot,
    system: System,
    cores: Vec<Core>,
    breakpoints: Breakpoints,
    /// The CPU and the address of the last reported stop.
    passed: Option<(usize, u32)>,
}

impl Mcu {
    /// A device after power-on, with erased flash. Load a program, then call `reset`.
    pub fn new(device: &'static Device, options: McuOptions) -> Result<Self, String> {
        let modules = modules::build(device, &options)?;
        let (fabric, wiring, levels) = wiring::connect(device, &modules, &options)?;
        let routes = routes::build(&modules);
        let map = map::Map::new(device, &modules);
        let (cores, views) = cpu::build(device)?;
        let allow = options.allow_unsupported;
        let mut mcu = Mcu {
            device,
            boot: options.boot,
            system: System::new(map, modules, routes, (fabric, wiring), views, allow),
            cores,
            breakpoints: Breakpoints::default(),
            passed: None,
        };
        // Without a program there can be no start address yet.
        let pc = mcu.start_address().unwrap_or(0);
        mcu.restart(ResetKind::PowerOn, pc, "power-on".into());
        for update in levels {
            mcu.system.deliver(update)?;
        }
        mcu.settle()?;
        mcu.system.notices.clear();
        Ok(mcu)
    }

    /// Writes a program or data into memories, through any of their addresses.
    pub fn load(&mut self, address: u32, bytes: &[u8]) -> Result<(), String> {
        let mut rest = bytes;
        let mut at = address;
        while !rest.is_empty() {
            let region = self.system.map.find(at);
            let Some((region, map::Target::Memory(n))) = region.map(|r| (r, r.target)) else {
                return Err(format!("no memory at 0x{at:08X}"));
            };
            let memory = &mut self.system.map.memories[n];
            let nominal = region.nominal(at);
            let room = memory.size() - (nominal - memory.base());
            let (now, later) = rest.split_at(rest.len().min(room as usize));
            memory.load(nominal, now).map_err(|e| e.to_string())?;
            for core in &mut self.cores {
                core.code_written(nominal, now.len() as u32);
            }
            at = at.wrapping_add(now.len() as u32);
            rest = later;
        }
        Ok(())
    }

    pub fn reset(&mut self, kind: ResetKind) -> Result<(), String> {
        self.apply_reset(kind, format!("{kind:?} reset"))?;
        self.settle()
    }
    pub fn now(&self) -> SimTime {
        self.system.now
    }
    /// Runs up to and including the events at `limit`. Afterwards `now` is `limit`, unless
    /// something else stopped the run.
    pub fn run_until(&mut self, limit: SimTime, observer: &mut dyn Observer) -> Stop {
        self.run(limit, None, observer)
    }
    /// Executes one instruction of one CPU. The others keep up in time. If the CPU does not run,
    /// the step is the next event of the device.
    pub fn step(&mut self, core: usize, observer: &mut dyn Observer) -> Stop {
        if core >= self.cores.len() {
            return Stop::Idle;
        }
        self.run(SimTime::MAX, Some(core), observer)
    }

    pub fn pads(&self) -> impl Iterator<Item = &str> {
        self.system.wiring.names.iter().map(String::as_str)
    }
    /// A pad by its name, or an analog input by its `AN` name.
    fn pad_id(&self, name: &str) -> Option<PadId> {
        let bank = self.system.fabric.bank(self.system.wiring.bank)?;
        bank.pad_id(name)
            .or_else(|| bank.pad_id(&self.device.pad(name)?.name))
    }
    pub fn pad(&self, name: &str) -> Option<PadStatus> {
        let bank = self.system.fabric.bank(self.system.wiring.bank)?;
        bank.status(self.pad_id(name)?)
    }
    /// Drives a pad from outside. `Drive::Released` lets it go.
    pub fn drive(&mut self, pad: &str, drive: Drive) -> Result<(), String> {
        let id = self.pad_id(pad).ok_or_else(|| format!("no pad {pad}"))?;
        let bank = self.system.wiring.bank;
        self.with_fabric(|fabric, now| {
            let update = fabric.stimulate(now, bank, id, drive, DriveReason::Stimulus);
            update.map(|u| ((), u)).map_err(|e| e.to_string())
        })
    }
    pub fn fabric(&self) -> &Fabric {
        &self.system.fabric
    }
    /// Changes nets, links or faults. The device sees the result at once, an observer in the
    /// next run.
    pub fn with_fabric<R>(
        &mut self,
        f: impl FnOnce(&mut Fabric, SimTime) -> Result<(R, FabricUpdate), String>,
    ) -> Result<R, String> {
        let (result, update) = f(&mut self.system.fabric, self.system.now)?;
        self.system.deliver(update)?;
        self.settle()?;
        Ok(result)
    }

    pub fn cores(&self) -> usize {
        self.cores.len()
    }
    pub fn core(&self, n: usize) -> Option<&Core> {
        self.cores.get(n)
    }
    pub fn core_mut(&mut self, n: usize) -> Option<&mut Core> {
        self.cores.get_mut(n)
    }
    /// Reads memory as a CPU sees it, without side effects. Registers are read as whole words.
    pub fn peek(&self, core: usize, address: u32, out: &mut [u8]) -> bool {
        let mut at = address;
        for chunk in out.chunks_mut(4) {
            let global = self.canonical(core, at);
            let word = match self.peek_word(global & !3) {
                Some(word) => u64::from(word) >> (8 * (global & 3)),
                None => return false,
            };
            let first = 4 - (global & 3) as usize;
            let mut bytes = word.to_le_bytes();
            if chunk.len() > first {
                let Some(next) = self.peek_word((global & !3).wrapping_add(4)) else {
                    return false;
                };
                bytes[first..first + 4].copy_from_slice(&next.to_le_bytes());
            }
            chunk.copy_from_slice(&bytes[..chunk.len()]);
            at = at.wrapping_add(4);
        }
        true
    }
    fn peek_word(&self, address: u32) -> Option<u32> {
        let region = self.system.map.find(address)?;
        let map::Target::Cpu(n) = region.target else {
            let word = self.system.peek(address, Width::Word)?;
            return Some(word as u32);
        };
        let core = self.cores.get(n)?;
        let offset = region.offset(address);
        match offset.checked_sub(0x1_0000) {
            Some(offset) => core.read_csfr(offset as u16).ok(),
            None => core.read_sfr(offset).ok(),
        }
    }
    /// Changes memory for a debugger, flash included. Registers of modules refuse.
    pub fn poke(&mut self, core: usize, address: u32, data: &[u8]) -> bool {
        let global = self.canonical(core, address);
        self.load(global, data).is_ok()
    }
    pub fn breakpoints_mut(&mut self) -> &mut Breakpoints {
        &mut self.breakpoints
    }
    /// The non-cached address on the bus for an address that a CPU uses.
    pub fn canonical(&self, core: usize, address: u32) -> u32 {
        match self.system.views.get(core) {
            Some(view) => view.global(address),
            None => debug::uncached(address),
        }
    }
    /// Instructions since the device exists.
    pub fn instructions(&self, core: usize) -> u64 {
        self.system.cpus.get(core).map_or(0, |c| c.instructions)
    }

    /// What is modeled, by module. Modules without a model are in the list too.
    pub fn capabilities(&self) -> Vec<(String, Capability)> {
        let modules = self.system.modules.iter();
        let modeled = modules.flat_map(|m| {
            let list = m.model.get().capabilities().into_iter();
            list.map(|c| (m.name.clone(), c))
        });
        let absent = self.system.map.absent.iter().map(|name| {
            let capability = Capability {
                feature: "registers and memory".into(),
                status: CapabilityStatus::Unsupported,
                note: "no model, an access stops the run".into(),
            };
            (name.clone(), capability)
        });
        modeled.chain(absent).collect()
    }
    /// Accesses without a model so far, with `allow_unsupported`.
    pub fn unsupported_counts(&self) -> &BTreeMap<String, u64> {
        &self.system.unsupported
    }
}
