use serde::{Deserialize, Serialize};
use tricore_memory::Access;

const DATA_RANGES: usize = 18;
const CODE_RANGES: usize = 10;
const SETS: usize = 6;

/// A lower bound that belongs to the range and an upper bound that does not.
type Bounds = [u32; 2];

/// Purpose: Hold the protection ranges and sets, and decide whether an access is allowed.
/// Rationale: The registers live here and not with the others, because every access reads them.
/// Assumptions: An access is allowed when each granule that it touches lies in some enabled range.
/// The architecture manual, which defines accesses across a boundary, is not available locally.
/// Requirements: None
/// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD TC3xx, Infra/Sfr/TC37x/IfxCpu_regdef.h, DPR, CPR, DPRE, DPWE and CPXE
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Protection {
    data: [Bounds; DATA_RANGES],
    code: [Bounds; CODE_RANGES],
    execute: [u32; SETS],
    read: [u32; SETS],
    write: [u32; SETS],
}

fn covered(ranges: &[Bounds], enabled: u32, addr: u32) -> bool {
    ranges
        .iter()
        .enumerate()
        .any(|(i, [low, high])| enabled >> i & 1 != 0 && *low <= addr && addr < *high)
}

impl Protection {
    /// The register at an offset.
    pub fn cell(&mut self, offset: u16) -> Option<&mut u32> {
        let index = |base: u16| usize::from(offset - base) / 4;
        let bound = |base: u16| (index(base) / 2, index(base) % 2);
        match offset {
            0xC000..=0xC08C => {
                let (range, side) = bound(0xC000);
                self.data.get_mut(range)?.get_mut(side)
            }
            0xD000..=0xD04C => {
                let (range, side) = bound(0xD000);
                self.code.get_mut(range)?.get_mut(side)
            }
            0xE000..=0xE00C => self.execute.get_mut(index(0xE000)),
            0xE010..=0xE01C => self.read.get_mut(index(0xE010)),
            0xE020..=0xE02C => self.write.get_mut(index(0xE020)),
            0xE040..=0xE044 => self.execute.get_mut(4 + index(0xE040)),
            0xE050..=0xE054 => self.read.get_mut(4 + index(0xE050)),
            0xE060..=0xE064 => self.write.get_mut(4 + index(0xE060)),
            _ => None,
        }
    }
    pub fn value(&self, offset: u16) -> Option<u32> {
        // The map of offsets exists once. A copy of this small state is cheap enough for MFCR.
        self.clone().cell(offset).copied()
    }

    /// `None` when the protection set does not exist.
    pub fn allows(&self, set: u32, access: Access, addr: u32, len: u32) -> Option<bool> {
        let set = set as usize;
        let (ranges, enabled, granule) = match access {
            Access::Fetch => (&self.code[..], self.execute.get(set)?, 32),
            Access::Read => (&self.data[..], self.read.get(set)?, 8),
            Access::Write => (&self.data[..], self.write.get(set)?, 8),
        };
        let last = addr.wrapping_add(len - 1);
        let inside = |a| covered(ranges, *enabled, a);
        Some(inside(addr) && ((addr ^ last) & !(granule - 1) == 0 || inside(last)))
    }
}
