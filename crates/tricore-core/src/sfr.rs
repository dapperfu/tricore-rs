//! The registers of a CPU that are only memory-mapped: offsets 0 to 0xFFFF of its block.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tricore_memory::BusErrorKind;

const FLASHCON0: u32 = 0x1100;
const FLASHCON4: u32 = 0x1110;
const KRST0: u32 = 0xD000;
const KRST1: u32 = 0xD004;
const KRSTCLR: u32 = 0xD008;
const OSEL: u32 = 0xFB00;
const ALL: u32 = 0xFFFF_FFFF;

enum Kind {
    Value {
        write: u32,
        reset: u32,
    },
    /// A master access enable. Only the open state is modeled.
    AccessEnable,
    Off(&'static str),
    KernelReset,
    Clear,
    Unsupported,
}

/// The safety protection blocks hold eight regions of four registers: lower and upper address,
/// and two write enables. The read enables follow at 0x80.
fn region(offset: u32) -> Kind {
    match offset & 0xF {
        0 | 4 if offset & 0x80 == 0 => Kind::Value {
            write: 0xFFFF_FFE0,
            reset: 0,
        },
        8 | 0xC => Kind::AccessEnable,
        _ => Kind::Unsupported,
    }
}

fn kind(offset: u32) -> Option<Kind> {
    Some(match offset {
        _ if !offset.is_multiple_of(4) => return None,
        FLASHCON0 => Kind::Value {
            write: 0x3F3F_3F3F,
            reset: 0x3F3F_3F3F,
        },
        0x1104..=FLASHCON4 => Kind::Unsupported,
        KRST0 | KRST1 => Kind::KernelReset,
        KRSTCLR => Kind::Clear,
        0xE000..0xE100 | 0xE200..0xE300 => region(offset),
        0xE100 | 0xE104 | 0xE110 | 0xE114 => Kind::AccessEnable,
        OSEL => Kind::Off("overlay"),
        0xFB10..0xFC90 => match (offset - 0xFB10) / 4 % 3 {
            0 => Kind::Off("overlay"),
            1 => Kind::Value {
                write: 0x0FFF_FFE0,
                reset: 0,
            },
            _ => Kind::Value {
                write: 0x0001_FFE0,
                reset: 0x0FFE_0000,
            },
        },
        _ => return None,
    })
}

/// Purpose: Serve the registers of the CPU block that are not core registers.
/// Constraints: The functions behind them are not modeled. Therefore the values that leave a
/// function inactive are accepted, and any other value is an unsupported write: access enables
/// must stay open, overlay and the module reset must stay off.
/// Assumptions: The reset value of the access enables is all ones. The family manual, which
/// defines it, is not available locally.
/// Requirements: None
/// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: Infineon AURIX TC37x User's Manual Appendix V2.0.0, tables 17 and 20
/// Reference: iLLD TC3xx, Infra/Sfr/TC37x/IfxCpu_regdef.h
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ModuleRegisters {
    written: BTreeMap<u32, u32>,
}

fn unsupported(what: &str, offset: u32) -> BusErrorKind {
    BusErrorKind::Unsupported {
        what: format!("CPU register at offset 0x{offset:05X}: {what}"),
    }
}

impl ModuleRegisters {
    pub fn read(&self, offset: u32) -> Result<u32, BusErrorKind> {
        match kind(offset).ok_or(BusErrorKind::Denied)? {
            Kind::Value { reset, .. } => Ok(*self.written.get(&offset).unwrap_or(&reset)),
            Kind::AccessEnable => Ok(ALL),
            Kind::Off(_) | Kind::KernelReset | Kind::Clear => Ok(0),
            Kind::Unsupported => Err(unsupported("no model", offset)),
        }
    }

    pub fn write(&mut self, offset: u32, data: u32) -> Result<(), BusErrorKind> {
        match kind(offset).ok_or(BusErrorKind::Denied)? {
            Kind::Value { write, reset } => {
                self.written.insert(offset, reset & !write | data & write);
                Ok(())
            }
            Kind::AccessEnable if data == ALL => Ok(()),
            Kind::AccessEnable => Err(unsupported("restricting bus masters", offset)),
            Kind::Off(_) if data == 0 => Ok(()),
            Kind::Off(what) => Err(unsupported(what, offset)),
            Kind::KernelReset if data & 1 == 0 => Ok(()),
            Kind::KernelReset => Err(unsupported("CPU module reset", offset)),
            Kind::Clear => Ok(()),
            Kind::Unsupported => Err(unsupported("no model", offset)),
        }
    }
}
