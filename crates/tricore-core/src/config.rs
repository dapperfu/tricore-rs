use serde::{Deserialize, Serialize};
use tricore_memory::MasterId;

/// An address range of the device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub base: u32,
    pub size: u32,
}

impl Window {
    pub const fn new(base: u32, size: u32) -> Self {
        Window { base, size }
    }
    pub const fn contains(self, addr: u32) -> bool {
        addr.wrapping_sub(self.base) < self.size
    }
    /// Whether `len` bytes at `offset` fit.
    pub(crate) const fn holds(self, offset: u32, len: u32) -> bool {
        len <= self.size && offset <= self.size - len
    }
}

/// What a device decides about a CPU. The defaults are CPU0 of TC37x.
///
/// Reference: Infineon AURIX TC37x User's Manual Appendix V2.0.0, table 16
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoreConfig {
    /// CORE_ID. It also selects the register block at 0xF8800000 + id * 0x20000. CPU5 of TC39x
    /// has id 6.
    pub core_id: u8,
    /// Bus address and size of the scratchpads behind the local views 0xD0000000 and 0xC0000000.
    pub dspr_base: u32,
    pub dspr_size: u32,
    pub pspr_base: u32,
    pub pspr_size: u32,
    /// The local DLMU and program flash bank, at their non-cached addresses. They only decide
    /// which source an integrity error names.
    pub dlmu: Window,
    pub flash: Window,
    /// Cache sizes, as DCON2 and PCON2 report them.
    pub dcache_size: u32,
    pub pcache_size: u32,
    /// SYSCON.BHALT after reset: the CPU waits until another master starts it.
    pub boot_halt: bool,
    /// The value of CPU_ID. `None` makes a read unsupported.
    pub cpu_id: Option<u32>,
    /// The value of CUS_ID, which the customer chooses.
    pub customer_id: u8,
    pub master: MasterId,
}

impl Default for CoreConfig {
    fn default() -> Self {
        CoreConfig {
            core_id: 0,
            dspr_base: 0x7000_0000,
            dspr_size: 240 * 1024,
            pspr_base: 0x7010_0000,
            pspr_size: 64 * 1024,
            dlmu: Window::new(0xB000_0000, 64 * 1024),
            flash: Window::new(0xA000_0000, 3 * 1024 * 1024),
            dcache_size: 16 * 1024,
            pcache_size: 32 * 1024,
            boot_halt: false,
            cpu_id: None,
            customer_id: 0,
            master: MasterId(0),
        }
    }
}

impl CoreConfig {
    pub(crate) fn dspr(&self) -> Window {
        Window::new(self.dspr_base, self.dspr_size)
    }
    pub(crate) fn pspr(&self) -> Window {
        Window::new(self.pspr_base, self.pspr_size)
    }
    /// The memory-mapped view of this CPU's own core registers.
    pub(crate) fn csfr(&self) -> Window {
        Window::new(self.sfr().base + 0x1_0000, 0x1_0000)
    }
    /// The other registers of this CPU's own register block.
    pub(crate) fn sfr(&self) -> Window {
        let block = u32::from(self.core_id) * 0x2_0000;
        Window::new(0xF880_0000 + block, 0x1_0000)
    }
}
