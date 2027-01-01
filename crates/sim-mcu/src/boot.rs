//! Where CPU0 starts.
use crate::map::{Map, Target};
use crate::{Boot, Mcu};
use tricore_debug::BootHeader;

/// The four boot mode headers, and the copy of each.
const ORIGINAL: u32 = 0xAF40_0000;
const COPY: u32 = 0xAF40_1000;
const BLOCK: u32 = 0x200;

/// Purpose: Find the start address as the boot firmware does, without running it.
/// Rationale: The first valid header wins, and the copy of a header serves when the original is
/// damaged.
/// Constraints: The mode bits of the header are not interpreted, and the confirmation code only
/// has to be there. Alternate boot modes and the HSM have no model.
/// Requirements: None
/// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: AURIX TC37x User's Manual V2.0.0, memory map, UCB_BMHD0_ORIG to UCB_BMHD3_COPY
/// Reference: iLLD TC3xx, IfxFlash_cfg_TC37x.c, addresses of UCB0 to UCB3 and UCB8 to UCB11
fn from_header(map: &Map) -> Result<u32, String> {
    let mut reasons = Vec::new();
    for n in 0..4 {
        for base in [ORIGINAL, COPY] {
            let addr = base + n * BLOCK;
            let Some(bytes) = block(map, addr) else {
                continue;
            };
            match BootHeader::parse(bytes) {
                Ok(header) if header.confirmation == BootHeader::CONFIRMATION => {
                    return Ok(header.start);
                }
                Ok(header) => reasons.push(format!(
                    "0x{addr:08X}: the confirmation code is 0x{:08X}",
                    header.confirmation
                )),
                Err(tricore_debug::BootHeaderError::Id(0)) => {}
                Err(error) => reasons.push(format!("0x{addr:08X}: {error}")),
            }
        }
    }
    let details = match reasons.is_empty() {
        true => "all are erased".into(),
        false => reasons.join("; "),
    };
    Err(format!("no valid boot mode header in the UCB: {details}"))
}

fn block(map: &Map, addr: u32) -> Option<&[u8]> {
    let Target::Memory(n) = map.find(addr)?.target else {
        return None;
    };
    let memory = &map.memories[n];
    let start = (addr - memory.base()) as usize;
    memory.bytes().get(start..start + BLOCK as usize)
}

impl Mcu {
    pub(crate) fn start_address(&self) -> Result<u32, String> {
        match self.boot {
            Boot::Entry(pc) => Ok(pc),
            Boot::Header => from_header(&self.system.map),
        }
    }
}
