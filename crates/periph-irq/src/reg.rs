//! Byte lanes of 32-bit registers, and access faults.
use sim_periph::Ctx;
use tricore_memory::{Access, BusError, BusErrorKind, Width};

/// A write of 8, 16 or 32 bits, moved to its place in the 32-bit register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lanes {
    pub data: u32,
    pub mask: u32,
}

impl Lanes {
    pub const fn word(data: u32) -> Self {
        Lanes {
            data,
            mask: u32::MAX,
        }
    }
    /// `None` for a misaligned or 64-bit access.
    pub fn new(offset: u32, width: Width, data: u32) -> Option<Self> {
        let (shift, mask) = lane(offset, width)?;
        Some(Lanes {
            data: (data & mask) << shift,
            mask: mask << shift,
        })
    }
    /// The register value after the write, where only `writable` bits can change.
    pub const fn merge(self, old: u32, writable: u32) -> u32 {
        let m = self.mask & writable;
        old & !m | self.data & m
    }
    /// Whether the write has a one in any of `bits`.
    pub const fn strobe(self, bits: u32) -> bool {
        self.data & self.mask & bits != 0
    }
}

fn lane(offset: u32, width: Width) -> Option<(u32, u32)> {
    let bytes = width.bytes();
    (bytes <= 4 && offset.is_multiple_of(bytes))
        .then(|| (8 * (offset & 3), (width.mask() & 0xFFFF_FFFF) as u32))
}

/// The addressed part of a register, right-aligned.
pub fn extract(offset: u32, width: Width, word: u32) -> Option<u32> {
    lane(offset, width).map(|(shift, mask)| word >> shift & mask)
}

/// What a register access can fail with, before the address is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Denied,
    Unsupported(&'static str),
}

impl Fault {
    pub fn at(self, offset: u32, width: Width, access: Access) -> BusError {
        BusError {
            addr: offset,
            access,
            width,
            kind: match self {
                Fault::Denied => BusErrorKind::Denied,
                Fault::Unsupported(what) => BusErrorKind::Unsupported { what: what.into() },
            },
        }
    }
}

/// Write protection of a register, in the terms of the register overview tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    /// SV
    Supervisor,
    /// SV,E
    Endinit,
    /// SV,SE
    Safety,
    /// BE
    ReadOnly,
}

impl Guard {
    pub fn check(self, ctx: &Ctx) -> Result<(), Fault> {
        let r = ctx.requester();
        let open = match self {
            Guard::Supervisor => true,
            Guard::Endinit => r.endinit_open,
            Guard::Safety => r.safety_open,
            Guard::ReadOnly => false,
        };
        (r.supervisor && open).then_some(()).ok_or(Fault::Denied)
    }
}
