//! Access faults, write protection, byte lanes and state encoding.
use serde::{Serialize, de::DeserializeOwned};
use sim_periph::{Ctx, StateError};
use tricore_memory::{Access, BusError, BusErrorKind, Width};

/// What a register access can fail with, before the address is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    Denied,
    Unsupported(&'static str),
}

impl Fault {
    pub fn at(self, addr: u32, width: Width, access: Access) -> BusError {
        let kind = match self {
            Fault::Denied => BusErrorKind::Denied,
            Fault::Unsupported(what) => BusErrorKind::Unsupported { what: what.into() },
        };
        BusError {
            addr,
            access,
            width,
            kind,
        }
    }
}

/// Write protection, in the terms of the register overview tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    /// U,SV
    Open,
    /// SV,E
    Endinit,
    /// SV,SE
    Safety,
}

impl Guard {
    pub fn check(self, ctx: &Ctx) -> Result<(), Fault> {
        let r = ctx.requester();
        let open = match self {
            Guard::Open => true,
            Guard::Endinit => r.supervisor && r.endinit_open,
            Guard::Safety => r.supervisor && r.safety_open,
        };
        open.then_some(()).ok_or(Fault::Denied)
    }
}

/// Position and mask of an access in its 32-bit register. `None` if it is misaligned or wider.
fn lane(offset: u32, width: Width) -> Option<(u32, u32)> {
    let bytes = width.bytes();
    (bytes <= 4 && offset.is_multiple_of(bytes))
        .then(|| (8 * (offset & 3), (width.mask() & 0xFFFF_FFFF) as u32))
}

/// The addressed part of a register, right-aligned.
pub fn extract(offset: u32, width: Width, word: u32) -> Result<u32, Fault> {
    let (shift, mask) = lane(offset, width).ok_or(Fault::Denied)?;
    Ok(word >> shift & mask)
}

/// A write of 8, 16 or 32 bits, moved to its place in the 32-bit register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lanes {
    /// Zero outside of `mask`.
    pub data: u32,
    pub mask: u32,
}

impl Lanes {
    pub fn new(offset: u32, width: Width, data: u32) -> Result<Self, Fault> {
        let (shift, mask) = lane(offset, width).ok_or(Fault::Denied)?;
        Ok(Lanes {
            data: (data & mask) << shift,
            mask: mask << shift,
        })
    }
    /// The register value after the write, where only `writable` bits can change.
    pub fn merge(self, old: u32, writable: u32) -> u32 {
        let m = self.mask & writable;
        old & !m | self.data & m
    }
}

/// Bits `low..low + width` of a register.
pub fn field(word: u32, low: u32, width: u32) -> u32 {
    word >> low & ((1 << width) - 1)
}
pub fn bit(word: u32, n: u32) -> bool {
    word >> n & 1 != 0
}

pub fn save<T: Serialize>(state: &T) -> Vec<u8> {
    // These states hold only data that postcard always encodes.
    postcard::to_stdvec(state).unwrap_or_default()
}
pub fn load<T: DeserializeOwned>(state: &[u8]) -> Result<T, StateError> {
    postcard::from_bytes(state).map_err(|e| StateError(e.to_string()))
}
