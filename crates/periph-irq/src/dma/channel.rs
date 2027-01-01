//! One DMA channel: the transaction control set, its fields and the address arithmetic.
//!
//! Field positions and codes: iLLD IfxDma_regdef.h and the enumerations of IfxDma.h.
use super::crc::crc32;
use serde::{Deserialize, Serialize};

/// Bits of CHCSR.
pub mod chcsr {
    pub const TCOUNT: u32 = 0x3FFF;
    pub const WRPS: u32 = 1 << 16;
    pub const WRPD: u32 = 1 << 17;
    pub const ICH: u32 = 1 << 18;
    pub const IPM: u32 = 1 << 19;
    pub const SWB: u32 = 1 << 24;
    pub const CWRP: u32 = 1 << 25;
    pub const CICH: u32 = 1 << 26;
    pub const SIT: u32 = 1 << 27;
    pub const SCH: u32 = 1 << 31;
}

/// Bits of TSR.
pub mod tsr {
    pub const RST: u32 = 1;
    pub const HTRE: u32 = 1 << 1;
    pub const TRL: u32 = 1 << 2;
    pub const CH: u32 = 1 << 3;
    pub const ETRL: u32 = 1 << 4;
    pub const HLTREQ: u32 = 1 << 8;
    pub const HLTACK: u32 = 1 << 9;
    pub const ECH: u32 = 1 << 16;
    pub const DCH: u32 = 1 << 17;
    pub const CTL: u32 = 1 << 18;
    pub const HLTCLR: u32 = 1 << 24;
}

pub const ADICR_BITS: u32 = 0xFF7F_FFFF;
pub const CHCFGR_BITS: u32 = 0x1FFF_3FFF;

/// DMA moves in a transfer for each code of CHCFGR.BLKM.
const MOVES: [u8; 8] = [1, 2, 4, 8, 16, 3, 5, 9];

const fn field(word: u32, low: u32, width: u32) -> u32 {
    word >> low & ((1 << width) - 1)
}
const fn flag(word: u32, bit: u32) -> bool {
    word >> bit & 1 != 0
}

/// What ADICR.SHCT selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shadow {
    None,
    /// The direct write variants only allow software to write SHADR.
    Source {
        direct: bool,
    },
    Destination {
        direct: bool,
    },
    LinkedList,
    AccumulatedLinkedList,
    SafeLinkedList,
    /// Double buffering, conditional linked list and reserved codes.
    Unsupported,
}

impl Shadow {
    pub const fn is_list(self) -> bool {
        matches!(
            self,
            Shadow::LinkedList | Shadow::AccumulatedLinkedList | Shadow::SafeLinkedList
        )
    }
}

/// The DMARAM words of a channel in address order, and its state outside the DMARAM. CHCSR and
/// TSR keep only their status bits. TSR.CH is not here but in the request set of the module.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub rdcrc: u32,
    pub sdcrc: u32,
    pub sadr: u32,
    pub dadr: u32,
    pub adicr: u32,
    pub chcfgr: u32,
    pub shadr: u32,
    pub chcsr: u32,
    pub tsr: u32,
    pub hrr: u32,
    pub susenr: u32,
}

impl Channel {
    pub const fn words(&self) -> [u32; 8] {
        [
            self.rdcrc,
            self.sdcrc,
            self.sadr,
            self.dadr,
            self.adicr,
            self.chcfgr,
            self.shadr,
            self.chcsr,
        ]
    }
    pub const fn shadow(&self) -> Shadow {
        match field(self.adicr, 16, 4) {
            0 => Shadow::None,
            1 => Shadow::Source { direct: false },
            2 => Shadow::Destination { direct: false },
            5 => Shadow::Source { direct: true },
            6 => Shadow::Destination { direct: true },
            12 => Shadow::LinkedList,
            13 => Shadow::AccumulatedLinkedList,
            14 => Shadow::SafeLinkedList,
            _ => Shadow::Unsupported,
        }
    }
    pub const fn stamp(&self) -> bool {
        flag(self.adicr, 22)
    }
    pub const fn whole_transaction(&self) -> bool {
        flag(self.chcfgr, 19)
    }
    pub const fn continuous(&self) -> bool {
        flag(self.chcfgr, 20)
    }
    pub const fn daisy_chained(&self) -> bool {
        flag(self.chcfgr, 28)
    }
    pub const fn swapped(&self) -> bool {
        flag(self.chcfgr, 27)
    }
    pub const fn pattern_detection(&self) -> bool {
        field(self.chcfgr, 24, 2) != 0
    }
    pub const fn moves(&self) -> u8 {
        MOVES[field(self.chcfgr, 16, 3) as usize]
    }
    /// Bytes of one move, from CHDW. `None` for a reserved code.
    pub const fn move_bytes(&self) -> Option<u32> {
        match field(self.chcfgr, 21, 3) {
            code @ 0..=5 => Some(1 << code),
            _ => None,
        }
    }
    pub const fn count(&self) -> u32 {
        self.chcsr & chcsr::TCOUNT
    }
    pub const fn set_count(&mut self, count: u32) {
        self.chcsr = self.chcsr & !chcsr::TCOUNT | count & chcsr::TCOUNT;
    }
    /// Transfers of a transaction. TREL 0 counts as 1 (iLLD IfxDma_Dma_setChannelTransferCount).
    pub const fn reload(&self) -> u32 {
        match field(self.chcfgr, 0, 14) {
            0 => 1,
            n => n,
        }
    }

    /// Moves a buffered address into place at the start of a transaction.
    pub fn take_shadow(&mut self) {
        let target = match self.shadow() {
            Shadow::Source { .. } => &mut self.sadr,
            Shadow::Destination { .. } => &mut self.dadr,
            _ => return,
        };
        if self.shadr != 0 {
            *target = std::mem::take(&mut self.shadr);
        }
    }

    /// Adds one move to both checksums. `data` is absent when the read failed.
    pub fn checksum(&mut self, data: Option<&[u8]>) {
        self.sdcrc = crc32(self.sdcrc, self.sadr.to_be_bytes());
        self.sdcrc = crc32(self.sdcrc, self.dadr.to_be_bytes());
        let swapped = self.swapped();
        for unit in data.unwrap_or_default().chunks(4) {
            self.rdcrc = if swapped {
                crc32(self.rdcrc, unit.iter().copied())
            } else {
                crc32(self.rdcrc, unit.iter().rev().copied())
            };
        }
    }

    /// Advances both addresses by one move. Returns whether a wrap interrupt is due.
    pub fn advance(&mut self, bytes: u32) -> bool {
        let a = self.adicr;
        let source = Step {
            bytes: bytes << field(a, 0, 3),
            up: flag(a, 3),
            buffer: flag(a, 20).then(|| field(a, 8, 4)),
        };
        let destination = Step {
            bytes: bytes << field(a, 4, 3),
            up: flag(a, 7),
            buffer: flag(a, 21).then(|| field(a, 12, 4)),
        };
        let (sadr, wrapped_source) = source.apply(self.sadr);
        let (dadr, wrapped_destination) = destination.apply(self.dadr);
        (self.sadr, self.dadr) = (sadr, dadr);
        if wrapped_source {
            self.chcsr |= chcsr::WRPS;
        }
        if wrapped_destination {
            self.chcsr |= chcsr::WRPD;
        }
        wrapped_source && flag(a, 24) || wrapped_destination && flag(a, 25)
    }

    /// Counts one finished transfer. Returns whether the channel interrupt is due.
    pub fn count_down(&mut self) -> bool {
        let count = self.count().saturating_sub(1);
        self.set_count(count);
        let every_transfer = flag(self.adicr, 26);
        let reached = every_transfer || count == field(self.adicr, 28, 4);
        if reached {
            self.chcsr |= chcsr::ICH;
        }
        reached && flag(self.adicr, 27)
    }
}

/// How an address changes after a move.
struct Step {
    bytes: u32,
    up: bool,
    /// Circular buffer: the number of low address bits that change.
    buffer: Option<u32>,
}

impl Step {
    fn apply(&self, addr: u32) -> (u32, bool) {
        let next = if self.up {
            addr.wrapping_add(self.bytes)
        } else {
            addr.wrapping_sub(self.bytes)
        };
        match self.buffer {
            None => (next, false),
            Some(bits) => {
                let low = (1 << bits) - 1;
                (addr & !low | next & low, (next ^ addr) & !low != 0)
            }
        }
    }
}
