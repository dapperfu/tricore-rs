//! One AURIX device: cores, bus, peripherals and pads.
#![forbid(unsafe_code)]

mod debug;

pub use debug::{Breakpoints, Observer, Silent, Stop};
use sim_definition::Device;
use sim_kernel::SimTime;
use sim_nets::Drive;
use sim_pads::{Fabric, FabricUpdate, PadStatus};
use sim_periph::{Capability, ResetKind};
use std::collections::BTreeMap;
use tricore_core::Core;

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
pub struct Mcu {
    fabric: Fabric,
    cores: Vec<Core>,
    breakpoints: Breakpoints,
    unsupported: BTreeMap<String, u64>,
}

impl Mcu {
    pub fn new(_device: &'static Device, _options: McuOptions) -> Result<Self, String> {
        Ok(Mcu {
            fabric: Fabric::new(),
            cores: Vec::new(),
            breakpoints: Breakpoints::default(),
            unsupported: BTreeMap::new(),
        })
    }
    /// Writes a program or data into a memory, through any of its addresses.
    pub fn load(&mut self, address: u32, _bytes: &[u8]) -> Result<(), String> {
        Err(format!("no memory at 0x{address:08X}"))
    }
    pub fn reset(&mut self, _kind: ResetKind) -> Result<(), String> {
        Ok(())
    }
    pub fn now(&self) -> SimTime {
        SimTime::ZERO
    }
    pub fn run_until(&mut self, _limit: SimTime, _observer: &mut dyn Observer) -> Stop {
        Stop::Idle
    }
    pub fn step(&mut self, _core: usize, _observer: &mut dyn Observer) -> Stop {
        Stop::Idle
    }

    pub fn pads(&self) -> impl Iterator<Item = &str> {
        std::iter::empty()
    }
    pub fn pad(&self, _name: &str) -> Option<PadStatus> {
        None
    }
    pub fn drive(&mut self, pad: &str, _drive: Drive) -> Result<(), String> {
        Err(format!("no pad {pad}"))
    }
    pub fn fabric(&self) -> &Fabric {
        &self.fabric
    }
    pub fn with_fabric<R>(
        &mut self,
        f: impl FnOnce(&mut Fabric, SimTime) -> Result<(R, FabricUpdate), String>,
    ) -> Result<R, String> {
        let now = self.now();
        f(&mut self.fabric, now).map(|(result, _)| result)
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
    pub fn peek(&self, _core: usize, _address: u32, _out: &mut [u8]) -> bool {
        false
    }
    pub fn poke(&mut self, _core: usize, _address: u32, _data: &[u8]) -> bool {
        false
    }
    pub fn breakpoints_mut(&mut self) -> &mut Breakpoints {
        &mut self.breakpoints
    }
    pub fn canonical(&self, _core: usize, address: u32) -> u32 {
        debug::uncached(address)
    }
    pub fn instructions(&self, _core: usize) -> u64 {
        0
    }
    pub fn save(&self) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
    pub fn restore(&mut self, _state: &[u8]) -> Result<(), String> {
        Ok(())
    }
    pub fn capabilities(&self) -> Vec<(String, Capability)> {
        Vec::new()
    }
    pub fn unsupported_counts(&self) -> &BTreeMap<String, u64> {
        &self.unsupported
    }
}
