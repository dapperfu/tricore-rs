//! Small helpers that all models of this crate share.
use crate::registers::RegisterBlock;
use serde::{Serialize, de::DeserializeOwned};
use sim_periph::{Capability, CapabilityStatus, StateError};
use tricore_memory::{Access, BusError, BusErrorKind, Width};

pub(crate) fn denied(addr: u32, access: Access, width: Width) -> BusError {
    BusError {
        addr,
        access,
        width,
        kind: BusErrorKind::Denied,
    }
}

pub(crate) fn unsupported(addr: u32, access: Access, width: Width, what: String) -> BusError {
    BusError {
        addr,
        access,
        width,
        kind: BusErrorKind::Unsupported { what },
    }
}

pub(crate) fn capability(feature: &str, status: CapabilityStatus, note: &str) -> Capability {
    Capability {
        feature: feature.into(),
        status,
        note: note.into(),
    }
}

/// Encodes the registers of a model and the state behind them.
pub(crate) fn save<S: Serialize>(registers: &RegisterBlock, state: &S) -> Vec<u8> {
    // Serialization into a vector fails only for types without a known length.
    postcard::to_allocvec(&(registers.values(), state)).unwrap_or_default()
}

pub(crate) fn load<S: DeserializeOwned>(
    registers: &mut RegisterBlock,
    bytes: &[u8],
) -> Result<S, StateError> {
    let (values, state) =
        postcard::from_bytes::<(Vec<u32>, S)>(bytes).map_err(|e| StateError(e.to_string()))?;
    registers.restore(values)?;
    Ok(state)
}
