use crate::{Access, BusError, BusErrorKind, BusResponse, Width};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Range;

/// Technology of a region, which decides how its content can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryKind {
    Sram,
    /// Written only by page programming and sector erase. Both sizes are in bytes.
    Flash {
        page: u32,
        sector: u32,
    },
}

/// Why a loader or flash operation was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MemoryError {
    OutOfRange { addr: u32, len: usize },
    NotFlash,
    Misaligned { addr: u32, len: usize },
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MemoryError::OutOfRange { addr, len } => {
                write!(f, "{len} bytes at 0x{addr:08X} are outside of the memory")
            }
            MemoryError::NotFlash => write!(f, "the memory is not flash"),
            MemoryError::Misaligned { addr, len } => {
                write!(f, "{len} bytes at 0x{addr:08X} are not whole flash units")
            }
        }
    }
}
impl std::error::Error for MemoryError {}

/// One contiguous memory at a fixed bus address.
///
/// Purpose: Hold the content of an SRAM or flash and apply the rules of its technology.
/// Rationale: Flash programming only sets bits, because an erased AURIX TC3xx flash cell reads 0.
/// Constraints: Unaligned accesses inside the region are served. Alignment is a rule of the
/// master. Injected errors stay until they are cleared or their sector is erased. Programming
/// a page twice merges the bits, and the ECC error that the chip would report is not modeled.
/// Requirements: None
/// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: Infineon AURIX TC37x User's Manual Appendix V2.0.0, 6.1
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    base: u32,
    kind: MemoryKind,
    data: Vec<u8>,
    /// Offsets with an uncorrectable error.
    errors: Vec<Range<u32>>,
}

fn overlaps(a: &Range<u32>, b: &Range<u32>) -> bool {
    a.start < b.end && b.start < a.end
}

impl Memory {
    /// A memory filled with zeros. That is the erased state of flash, and a choice for SRAM.
    /// The size is cut at the end of the address space.
    pub fn new(base: u32, size: u32, kind: MemoryKind) -> Self {
        let room = u32::MAX - base;
        Memory {
            base,
            kind,
            data: vec![0; size.min(room) as usize],
            errors: Vec::new(),
        }
    }
    pub fn sram(base: u32, size: u32) -> Self {
        Self::new(base, size, MemoryKind::Sram)
    }
    pub fn flash(base: u32, size: u32, page: u32, sector: u32) -> Self {
        Self::new(base, size, MemoryKind::Flash { page, sector })
    }

    pub fn base(&self) -> u32 {
        self.base
    }
    pub fn size(&self) -> u32 {
        self.data.len() as u32
    }
    pub fn kind(&self) -> MemoryKind {
        self.kind
    }
    pub fn contains(&self, addr: u32) -> bool {
        addr.wrapping_sub(self.base) < self.size()
    }
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }

    fn range(&self, addr: u32, len: usize) -> Result<Range<usize>, MemoryError> {
        let start = addr.wrapping_sub(self.base) as usize;
        match start.checked_add(len) {
            Some(end) if end <= self.data.len() => Ok(start..end),
            _ => Err(MemoryError::OutOfRange { addr, len }),
        }
    }

    #[inline]
    fn get(&self, addr: u32, width: Width) -> Option<u64> {
        let tail = self.data.get(addr.wrapping_sub(self.base) as usize..)?;
        Some(match width {
            Width::Byte => u64::from(*tail.first()?),
            Width::Half => u64::from(u16::from_le_bytes(*tail.first_chunk()?)),
            Width::Word => u64::from(u32::from_le_bytes(*tail.first_chunk()?)),
            Width::Double => u64::from_le_bytes(*tail.first_chunk()?),
        })
    }

    fn damaged(&self, addr: u32, width: Width) -> bool {
        let start = addr.wrapping_sub(self.base);
        let access = start..start.saturating_add(width.bytes());
        self.errors.iter().any(|e| overlaps(e, &access))
    }

    #[inline]
    pub fn read(&self, addr: u32, width: Width, access: Access) -> Result<BusResponse, BusError> {
        let fail = |kind| BusError {
            addr,
            access,
            width,
            kind,
        };
        let data = self
            .get(addr, width)
            .ok_or_else(|| fail(BusErrorKind::Unmapped))?;
        if !self.errors.is_empty() && self.damaged(addr, width) {
            return Err(fail(BusErrorKind::DataError));
        }
        Ok(BusResponse {
            data,
            wait_states: 0,
        })
    }

    /// A store from the bus. Flash denies it.
    #[inline]
    pub fn write(&mut self, addr: u32, width: Width, data: u64) -> Result<BusResponse, BusError> {
        let fail = |kind| BusError {
            addr,
            access: Access::Write,
            width,
            kind,
        };
        if self.kind != MemoryKind::Sram {
            return Err(fail(BusErrorKind::Denied));
        }
        let start = addr.wrapping_sub(self.base) as usize;
        let n = width.bytes() as usize;
        let target = self
            .data
            .get_mut(start..)
            .and_then(|tail| tail.get_mut(..n))
            .ok_or_else(|| fail(BusErrorKind::Unmapped))?;
        target.copy_from_slice(&data.to_le_bytes()[..n]);
        Ok(BusResponse::default())
    }

    /// Reads without regard to injected errors.
    pub fn peek(&self, addr: u32, width: Width) -> Option<u64> {
        self.get(addr, width)
    }

    /// Sets the content directly, for a loader or a debugger. It works on flash also.
    pub fn load(&mut self, addr: u32, bytes: &[u8]) -> Result<(), MemoryError> {
        let range = self.range(addr, bytes.len())?;
        self.data[range].copy_from_slice(bytes);
        Ok(())
    }

    fn units(&self, addr: u32, len: usize, unit: u32) -> Result<Range<usize>, MemoryError> {
        let range = self.range(addr, len)?;
        let unit = unit as usize;
        if !range.start.is_multiple_of(unit) || !len.is_multiple_of(unit) {
            return Err(MemoryError::Misaligned { addr, len });
        }
        Ok(range)
    }

    /// Programs whole pages. A 1 in `bytes` sets the bit, a 0 leaves it.
    pub fn program(&mut self, addr: u32, bytes: &[u8]) -> Result<(), MemoryError> {
        let MemoryKind::Flash { page, .. } = self.kind else {
            return Err(MemoryError::NotFlash);
        };
        let range = self.units(addr, bytes.len(), page)?;
        for (cell, new) in self.data[range].iter_mut().zip(bytes) {
            *cell |= new;
        }
        Ok(())
    }

    /// Erases whole sectors to 0.
    pub fn erase(&mut self, addr: u32, len: u32) -> Result<(), MemoryError> {
        let MemoryKind::Flash { sector, .. } = self.kind else {
            return Err(MemoryError::NotFlash);
        };
        let range = self.units(addr, len as usize, sector)?;
        let erased = range.start as u32..range.end as u32;
        self.data[range].fill(0);
        self.errors.retain(|e| !overlaps(e, &erased));
        Ok(())
    }

    /// Makes reads of these bytes fail with an uncorrectable data error.
    pub fn inject_error(&mut self, addr: u32, len: u32) -> Result<(), MemoryError> {
        let range = self.range(addr, len as usize)?;
        self.errors.push(range.start as u32..range.end as u32);
        Ok(())
    }
    pub fn clear_errors(&mut self) {
        self.errors.clear();
    }
}
