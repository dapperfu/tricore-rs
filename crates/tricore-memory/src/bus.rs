use serde::{Deserialize, Serialize};
use std::fmt;

/// Transaction size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Width {
    Byte,
    Half,
    Word,
    Double,
}

impl Width {
    pub const fn bytes(self) -> u32 {
        match self {
            Width::Byte => 1,
            Width::Half => 2,
            Width::Word => 4,
            Width::Double => 8,
        }
    }
    pub const fn mask(self) -> u64 {
        match self {
            Width::Byte => 0xFF,
            Width::Half => 0xFFFF,
            Width::Word => 0xFFFF_FFFF,
            Width::Double => u64::MAX,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Access {
    Fetch,
    Read,
    Write,
}

/// Bus master number, as the device's crossbar and protection units see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct MasterId(pub u8);

/// Attributes that travel with a transaction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Attrs {
    pub master: MasterId,
    pub supervisor: bool,
    /// Atomic read-modify-write, such as LDMST, SWAP.W and ST.T.
    pub locked: bool,
}

impl Attrs {
    pub const fn supervisor(master: MasterId) -> Self {
        Attrs {
            master,
            supervisor: true,
            locked: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum BusErrorKind {
    /// No device decodes the address.
    Unmapped,
    /// The device rejects the access: width, privilege or protection.
    Denied,
    /// The target reported an uncorrectable data error.
    DataError,
    /// The behavior exists on hardware but is not modeled. This stops the simulation; it is
    /// never delivered to the guest as a hardware fault.
    Unsupported { what: String },
}

/// A failed transaction with the context a diagnostic needs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusError {
    pub addr: u32,
    pub access: Access,
    pub width: Width,
    pub kind: BusErrorKind,
}

impl fmt::Display for BusError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match &self.kind {
            BusErrorKind::Unmapped => "unmapped address",
            BusErrorKind::Denied => "access denied",
            BusErrorKind::DataError => "data error",
            BusErrorKind::Unsupported { what } => what,
        };
        write!(
            f,
            "{:?} of {} bytes at 0x{:08X}: {what}",
            self.access,
            self.width.bytes(),
            self.addr
        )
    }
}
impl std::error::Error for BusError {}

/// Read data (right-aligned, zero-extended) and the wait states the target added.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BusResponse {
    pub data: u64,
    pub wait_states: u32,
}

/// Physical bus seen by a master. Data is little-endian: the byte at the lowest address is the
/// least significant byte of `data`.
pub trait Bus {
    fn read(
        &mut self,
        addr: u32,
        width: Width,
        access: Access,
        attrs: Attrs,
    ) -> Result<BusResponse, BusError>;
    fn write(
        &mut self,
        addr: u32,
        width: Width,
        data: u64,
        attrs: Attrs,
    ) -> Result<BusResponse, BusError>;
    /// Purpose: Give short ways to plain memory without side effects, errors or observers. A bus that answers
    /// `None` or `false` has done nothing, and the access takes the usual way.
    /// Requirements: None
    /// Plans: 38@plans/20270101_152202_faster-cpu-execution.md
    #[inline(always)]
    fn ram_read(&mut self, _addr: u32, _width: Width) -> Option<u64> {
        None
    }
    #[inline(always)]
    fn ram_write(&mut self, _addr: u32, _width: Width, _data: u64) -> bool {
        false
    }
    fn ram_read_area(&mut self, _addr: u32) -> Option<[u8; 64]> {
        None
    }
    fn ram_write_area(&mut self, _addr: u32, _data: &[u8; 64]) -> bool {
        false
    }
    /// Reads without side effects, for debuggers. `None` when that is impossible.
    fn peek(&self, addr: u32, width: Width) -> Option<u64>;
}
