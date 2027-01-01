//! Register access through byte lanes, and state encoding, for both models.

use serde::{Serialize, de::DeserializeOwned};
use sim_periph::StateError;
use tricore_memory::{Access, BusError, BusErrorKind, Width};

/// Why a register access failed, before the bus context is added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    Denied,
    Unsupported(String),
}

pub(crate) fn unsupported<T>(what: impl Into<String>) -> Result<T, Fault> {
    Err(Fault::Unsupported(what.into()))
}

pub(crate) fn bus_error(offset: u32, width: Width, access: Access, fault: Fault) -> BusError {
    BusError {
        addr: offset,
        access,
        width,
        kind: match fault {
            Fault::Denied => BusErrorKind::Denied,
            Fault::Unsupported(what) => BusErrorKind::Unsupported { what },
        },
    }
}

/// The part of a little-endian 32-bit register that an access touches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lanes {
    pub word: u32,
    pub mask: u32,
    shift: u32,
}

impl Lanes {
    /// `None` for a misaligned or 64-bit access.
    pub fn new(offset: u32, width: Width) -> Option<Self> {
        let bytes = width.bytes();
        if bytes > 4 || !offset.is_multiple_of(bytes) {
            return None;
        }
        let shift = (offset & 3) * 8;
        Some(Lanes {
            word: offset & !3,
            mask: (width.mask() as u32) << shift,
            shift,
        })
    }
    pub fn place(self, data: u32) -> u32 {
        (data << self.shift) & self.mask
    }
    pub fn extract(self, word: u32) -> u32 {
        (word & self.mask) >> self.shift
    }
}

/// Replaces the bits of `old` that `mask` selects.
pub(crate) fn merge(old: u32, new: u32, mask: u32) -> u32 {
    (old & !mask) | (new & mask)
}

/// Extracts `bits` bits of `word` from bit `lsb` up.
pub(crate) fn field(word: u32, lsb: u32, bits: u32) -> u32 {
    (word >> lsb) & ((1 << bits) - 1)
}

pub(crate) fn save<T: Serialize>(state: &T) -> Vec<u8> {
    // Encoding plain data into a vector has no failing case.
    postcard::to_stdvec(state).unwrap_or_default()
}

pub(crate) fn load<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, StateError> {
    match postcard::take_from_bytes::<T>(bytes) {
        Ok((state, [])) => Ok(state),
        Ok(_) => Err(StateError("trailing bytes".into())),
        Err(e) => Err(StateError(e.to_string())),
    }
}

/// Implements register access and state methods of `Peripheral` for a model that has
/// `rd(word, mask, ctx)`, `wr(word, value, mask, ctx)`, `pk(word)` and a serializable `st`.
macro_rules! word_registers {
    () => {
        fn read(
            &mut self,
            offset: u32,
            width: tricore_memory::Width,
            ctx: &mut sim_periph::Ctx,
        ) -> Result<u32, tricore_memory::BusError> {
            use $crate::regs::{Fault, Lanes, bus_error};
            Lanes::new(offset, width)
                .ok_or(Fault::Denied)
                .and_then(|l| Ok(l.extract(self.rd(l.word, ctx)?)))
                .map_err(|f| bus_error(offset, width, tricore_memory::Access::Read, f))
        }
        fn write(
            &mut self,
            offset: u32,
            width: tricore_memory::Width,
            data: u32,
            ctx: &mut sim_periph::Ctx,
        ) -> Result<(), tricore_memory::BusError> {
            use $crate::regs::{Fault, Lanes, bus_error};
            Lanes::new(offset, width)
                .ok_or(Fault::Denied)
                .and_then(|l| self.wr(l.word, l.place(data), l.mask, ctx))
                .map_err(|f| bus_error(offset, width, tricore_memory::Access::Write, f))
        }
        fn peek(&self, offset: u32, width: tricore_memory::Width) -> Option<u32> {
            let l = $crate::regs::Lanes::new(offset, width)?;
            Some(l.extract(self.pk(l.word).ok()?))
        }
        fn save(&self) -> Vec<u8> {
            $crate::regs::save(&self.st)
        }
        fn load(&mut self, state: &[u8]) -> Result<(), sim_periph::StateError> {
            self.st = $crate::regs::load(state)?;
            Ok(())
        }
    };
}
pub(crate) use word_registers;
