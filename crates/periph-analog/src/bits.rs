//! Bit fields and byte lanes of 32-bit registers, and access faults.
use sim_periph::Ctx;
use tricore_memory::{Access, BusError, BusErrorKind, Width};

/// Bits `lo` to `lo + width - 1`, right-aligned.
pub const fn field(word: u32, lo: u32, width: u32) -> u32 {
    word >> lo & ((1 << width) - 1)
}
pub const fn bit(word: u32, n: u32) -> bool {
    word >> n & 1 != 0
}
pub const fn flag(set: bool, n: u32) -> u32 {
    (set as u32) << n
}

/// A write of 8, 16 or 32 bits, moved to its place in the 32-bit register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lanes {
    data: u32,
    mask: u32,
}

impl Lanes {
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
    /// Like `merge`, if the write has a one in the write control bit `control`.
    pub const fn merge_if(self, old: u32, writable: u32, control: u32) -> u32 {
        if self.strobe(control) {
            self.merge(old, writable)
        } else {
            old
        }
    }
    /// The written ones, zero in lanes that are not written.
    pub const fn ones(self) -> u32 {
        self.data
    }
    pub const fn strobe(self, n: u32) -> bool {
        bit(self.data, n)
    }
    pub const fn touches(self, bits: u32) -> bool {
        self.mask & bits != 0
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

/// Which ENDINIT protection a register has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    /// Supervisor only.
    Supervisor,
    /// Supervisor with ENDINIT clear.
    Endinit,
    /// Supervisor with the safety ENDINIT clear.
    Safety,
}

impl Guard {
    pub fn check(self, ctx: &Ctx) -> Result<(), Fault> {
        let r = ctx.requester();
        let open = match self {
            Guard::Supervisor => true,
            Guard::Endinit => r.endinit_open,
            Guard::Safety => r.safety_open,
        };
        (r.supervisor && open).then_some(()).ok_or(Fault::Denied)
    }
}
