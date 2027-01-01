//! When a FIFO requests service.

use serde::{Deserialize, Serialize};

/// Purpose: The three request modes that ASCLIN and QSPI have in common.
/// Rationale: The iLLD names the modes and relies on them: its handlers fill or drain several
/// entries per request in combined mode, its DMA moves one entry per request.
/// Constraints: The exact conditions are the author's knowledge. The family manual is not
/// available locally.
/// Requirements: None
/// Plans: None
/// Reference: iLLD TC3xx, IfxAsclin_FifoInterruptMode and IfxQspi_FifoMode
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum MoveMode {
    /// Every move by the shift register while the level is at or past the threshold.
    Combined,
    /// One request per entry, as long as there is room or data.
    Single,
    /// The level crosses the threshold.
    Batch,
}

impl MoveMode {
    /// `None` for the reserved encoding.
    pub fn new(bits: u32) -> Option<Self> {
        match bits {
            0 => Some(MoveMode::Combined),
            1 => Some(MoveMode::Single),
            2 => Some(MoveMode::Batch),
            _ => None,
        }
    }
    /// The shift register took an entry. The threshold is reached at `level <= threshold`.
    pub fn refill_after_take(
        self,
        before: usize,
        after: usize,
        threshold: usize,
        depth: usize,
    ) -> bool {
        match self {
            MoveMode::Combined => after <= threshold,
            MoveMode::Single => before >= depth,
            MoveMode::Batch => before > threshold && after <= threshold,
        }
    }
    /// The bus wrote an entry.
    pub fn refill_after_write(self, after: usize, depth: usize) -> bool {
        self == MoveMode::Single && after < depth
    }
    /// The shift register delivered an entry. The threshold is reached at `level > threshold`.
    pub fn drain_after_put(self, before: usize, after: usize, threshold: usize) -> bool {
        match self {
            MoveMode::Combined => after > threshold,
            MoveMode::Single => before == 0,
            MoveMode::Batch => before <= threshold && after > threshold,
        }
    }
    /// The bus read an entry.
    pub fn drain_after_read(self, after: usize) -> bool {
        self == MoveMode::Single && after > 0
    }
}
