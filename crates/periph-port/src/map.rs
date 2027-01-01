//! Register addresses and write protection of a port module.
use crate::def::PortDef;
use sim_periph::Requester;

/// A register. The number is the first pin of a group, or the position in `PortDef::lvds`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reg {
    Out,
    Omr,
    Id,
    Iocr(usize),
    In,
    Pdr(usize),
    Esr,
    Pdisc,
    Pcsr,
    /// OMSR and OMSRx with the pins they cover.
    Omsr(u16),
    /// OMCR and OMCRx with the pins they cover.
    Omcr(u16),
    Lpcr(usize),
    Accen1,
    Accen0,
}

/// What a write needs, from the access mode column of the register tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Protection {
    /// `BE`: never writable.
    ReadOnly,
    /// `U,SV,P`: any mode, and the master enabled in ACCEN.
    Access,
    /// `SV,E,P`: supervisor mode with ENDINIT open, and the master enabled in ACCEN.
    Endinit,
    /// `SV,SE`: supervisor mode with the safety ENDINIT open.
    Safety,
}

/// Pins `first` to `first + count - 1`.
fn group(first: u32, count: u32) -> u16 {
    (((1u32 << count) - 1) << first) as u16
}

impl Reg {
    /// The register at a word offset. A group register exists if the port has one of its pins.
    pub fn at(def: &PortDef, offset: u32) -> Option<Reg> {
        let word = offset / 4;
        let quad = word & 3;
        let (reg, pins) = match offset {
            0x00 => (Reg::Out, u16::MAX),
            0x04 => (Reg::Omr, u16::MAX),
            0x08 => (Reg::Id, u16::MAX),
            0x10..0x20 => (Reg::Iocr(quad as usize), group(4 * quad, 4)),
            0x24 => (Reg::In, u16::MAX),
            0x40 | 0x44 => (Reg::Pdr(quad as usize), group(8 * quad, 8)),
            0x50 => (Reg::Esr, u16::MAX),
            0x60 => (Reg::Pdisc, u16::MAX),
            0x64 => (Reg::Pcsr, u16::MAX),
            0x70..0x80 => (Reg::Omsr(group(4 * quad, 4)), group(4 * quad, 4)),
            0x80..0x90 => (Reg::Omcr(group(4 * quad, 4)), group(4 * quad, 4)),
            0x90 => (Reg::Omsr(u16::MAX), u16::MAX),
            0x94 => (Reg::Omcr(u16::MAX), u16::MAX),
            0xA0..0xC0 => {
                let x = (word - 0xA0 / 4) as u8;
                let place = def.lvds.iter().position(|l| l.index == x)?;
                (Reg::Lpcr(place), u16::MAX)
            }
            0xF8 => (Reg::Accen1, u16::MAX),
            0xFC => (Reg::Accen0, u16::MAX),
            _ => return None,
        };
        (def.pins & pins != 0).then_some(reg)
    }

    fn protection(self) -> Protection {
        match self {
            Reg::Id | Reg::In => Protection::ReadOnly,
            Reg::Pdr(_) | Reg::Esr | Reg::Pdisc | Reg::Lpcr(_) => Protection::Endinit,
            Reg::Pcsr | Reg::Accen0 | Reg::Accen1 => Protection::Safety,
            _ => Protection::Access,
        }
    }

    /// Purpose: Decide whether a write reaches the register. A refused one ends in a bus error.
    /// Requirements: None
    /// Plans: 73@plans/20270101_013114_tricore-emulator-parallel-build.md
    /// Reference: AURIX TC37x User's Manual V2.0.0, tables 67 to 83, column Access Mode
    pub fn writable(self, by: Requester, accen0: u32) -> bool {
        // TAG IDs from 32 belong to ACCEN1, which has no bits.
        let enabled = accen0.checked_shr(by.master.0.into()).unwrap_or(0) & 1 != 0;
        match self.protection() {
            Protection::ReadOnly => false,
            Protection::Access => enabled,
            Protection::Endinit => enabled && by.supervisor && by.endinit_open,
            Protection::Safety => by.supervisor && by.safety_open,
        }
    }
}
