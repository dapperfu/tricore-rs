//! Names, offsets, writable bits and reset values of the core special function registers.
//!
//! Offsets and fields come from the device header, which is the same for every TC3xx device.
//! The ENDINIT rules of BIV, BTV, ISP, PMA0, PMA1, PCON0 and DCON0 come from the iLLD sequences.
//! The family manual is not available locally, so these facts rest on the author's knowledge of
//! the architecture: the reset values that are not 0, and safety ENDINIT for SMACON, COMPAT
//! and SEGEN.
//! Reference: iLLD TC3xx, Infra/Sfr/TC37x/IfxCpu_reg.h and IfxCpu_regdef.h

/// What limits a write, apart from the writable bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rule {
    Free,
    /// Needs the CPU ENDINIT to be open.
    Endinit,
    /// Needs the safety ENDINIT to be open.
    Safety,
    ReadOnly,
    /// Error flags. Writing 0 clears them.
    Flags,
}

/// One register, or an array of registers. `#` in the name is the index.
#[derive(Debug)]
pub(crate) struct Def {
    pub name: &'static str,
    pub offset: u16,
    pub count: u16,
    pub stride: u16,
    /// Index of the first element in the name.
    pub first: u16,
    /// Writable bits.
    pub write: u32,
    /// `None` when the value after reset has no source.
    pub reset: Option<u32>,
    pub rule: Rule,
}

const fn one(name: &'static str, offset: u16, write: u32, reset: u32, rule: Rule) -> Def {
    Def {
        name,
        offset,
        count: 1,
        stride: 4,
        first: 0,
        write,
        reset: Some(reset),
        rule,
    }
}
const fn many(name: &'static str, offset: u16, count: u16, stride: u16, write: u32) -> Def {
    Def {
        count,
        stride,
        ..one(name, offset, write, 0, Rule::Free)
    }
}
const fn from(first: u16, def: Def) -> Def {
    Def { first, ..def }
}
const fn unknown(name: &'static str, offset: u16, write: u32) -> Def {
    Def {
        reset: None,
        ..one(name, offset, write, 0, Rule::Free)
    }
}

pub(crate) const SEGEN: u16 = 0x1030;
pub(crate) const PMA2: u16 = 0x8108;
pub(crate) const DCON2: u16 = 0x9000;
pub(crate) const DSTR: u16 = 0x9010;
pub(crate) const DATR: u16 = 0x9018;
pub(crate) const DEADD: u16 = 0x901C;
pub(crate) const DIEAR: u16 = 0x9020;
pub(crate) const DIETR: u16 = 0x9024;
pub(crate) const PSTR: u16 = 0x9200;
pub(crate) const PCON1: u16 = 0x9204;
pub(crate) const PCON2: u16 = 0x9208;
pub(crate) const PIEAR: u16 = 0x9210;
pub(crate) const PIETR: u16 = 0x9214;
pub(crate) const COMPAT: u16 = 0x9400;
pub(crate) const FPU_TRAP_CON: u16 = 0xA000;
pub(crate) const FPU_TRAP_PC: u16 = 0xA004;
pub(crate) const FPU_TRAP_OPC: u16 = 0xA008;
pub(crate) const FPU_TRAP_SRC1: u16 = 0xA010;
pub(crate) const FPU_TRAP_SRC2: u16 = 0xA014;
pub(crate) const FPU_TRAP_SRC3: u16 = 0xA018;
pub(crate) const TPS_CON: u16 = 0xE400;
pub(crate) const TPS_TIMER0: u16 = 0xE404;
pub(crate) const TPS_TIMER2: u16 = 0xE40C;
pub(crate) const TPS_CLASS_EN: u16 = 0xE450;
pub(crate) const TR0_EVT: u16 = 0xF000;
pub(crate) const TR7_ADR: u16 = 0xF03C;
pub(crate) const CCTRL: u16 = 0xFC00;
pub(crate) const CCNT: u16 = 0xFC04;
pub(crate) const M3CNT: u16 = 0xFC14;
pub(crate) const DBGSR: u16 = 0xFD00;
pub(crate) const PCXI: u16 = 0xFE00;
pub(crate) const PSW: u16 = 0xFE04;
pub(crate) const PC: u16 = 0xFE08;
pub(crate) const SYSCON: u16 = 0xFE14;
pub(crate) const CPU_ID: u16 = 0xFE18;
pub(crate) const CORE_ID: u16 = 0xFE1C;
pub(crate) const BIV: u16 = 0xFE20;
pub(crate) const BTV: u16 = 0xFE24;
pub(crate) const ISP: u16 = 0xFE28;
pub(crate) const ICR: u16 = 0xFE2C;
pub(crate) const FCX: u16 = 0xFE38;
pub(crate) const LCX: u16 = 0xFE3C;
pub(crate) const CUS_ID: u16 = 0xFE50;

use Rule::{Endinit, Flags, Free, ReadOnly, Safety};

#[rustfmt::skip]
pub(crate) const DEFS: &[Def] = &[
    one("SEGEN", SEGEN, 0x8000_03FF, 0, Safety),
    one("TASK_ASI", 0x8004, 0x1F, 0x1F, Free),
    one("PMA0", 0x8100, 0xFFFF, 0x0300, Endinit),
    one("PMA1", 0x8104, 0xFFFF, 0x0300, Endinit),
    one("PMA2", PMA2, 0, 0xC000, ReadOnly),
    one("DCON2", DCON2, 0, 0, ReadOnly),
    one("SMACON", 0x900C, 0x0100_0000, 0, Safety),
    one("DSTR", DSTR, 0x011F_C04F, 0, Flags),
    one("DATR", DATR, 0x4608, 0, Flags),
    one("DEADD", DEADD, 0, 0, ReadOnly),
    one("DIEAR", DIEAR, 0, 0, ReadOnly),
    one("DIETR", DIETR, 1, 0, Flags),
    one("DCON0", 0x9040, 2, 2, Endinit),
    one("PSTR", PSTR, 0x5005, 0, Flags),
    one("PCON1", PCON1, 3, 0, Free),
    one("PCON2", PCON2, 0, 0, ReadOnly),
    one("PCON0", 0x920C, 2, 2, Endinit),
    one("PIEAR", PIEAR, 0, 0, ReadOnly),
    one("PIETR", PIETR, 1, 0, Flags),
    one("COMPAT", COMPAT, 0x18, 0xFFFF_FFFF, Safety),
    one("FPU_TRAP_CON", FPU_TRAP_CON, 0x007C_0002, 0, Free),
    one("FPU_TRAP_PC", FPU_TRAP_PC, 0, 0, ReadOnly),
    one("FPU_TRAP_OPC", FPU_TRAP_OPC, 0, 0, ReadOnly),
    one("FPU_TRAP_SRC1", FPU_TRAP_SRC1, 0, 0, ReadOnly),
    one("FPU_TRAP_SRC2", FPU_TRAP_SRC2, 0, 0, ReadOnly),
    one("FPU_TRAP_SRC3", FPU_TRAP_SRC3, 0, 0, ReadOnly),
    many("DPR#_L", 0xC000, 18, 8, 0xFFFF_FFF8),
    many("DPR#_U", 0xC004, 18, 8, 0xFFFF_FFF8),
    many("CPR#_L", 0xD000, 10, 8, 0xFFFF_FFE0),
    many("CPR#_U", 0xD004, 10, 8, 0xFFFF_FFE0),
    many("CPXE_#", 0xE000, 4, 4, 0x3FF),
    many("DPRE_#", 0xE010, 4, 4, 0x3_FFFF),
    many("DPWE_#", 0xE020, 4, 4, 0x3_FFFF),
    from(4, many("CPXE_#", 0xE040, 2, 4, 0x3FF)),
    from(4, many("DPRE_#", 0xE050, 2, 4, 0x3_FFFF)),
    from(4, many("DPWE_#", 0xE060, 2, 4, 0x3_FFFF)),
    one("TPS_CON", TPS_CON, 0, 0, ReadOnly),
    many("TPS_TIMER#", TPS_TIMER0, 3, 4, 0xFFFF_FFFF),
    one("TPS_EXTIM_ENTRY_LVAL", 0xE440, 0xFF0, 0, Free),
    one("TPS_EXTIM_ENTRY_CVAL", 0xE444, 0, 0, ReadOnly),
    one("TPS_EXTIM_EXIT_LVAL", 0xE448, 0xFF_FFF0, 0, Free),
    one("TPS_EXTIM_EXIT_CVAL", 0xE44C, 0, 0, ReadOnly),
    one("TPS_EXTIM_CLASS_EN", TPS_CLASS_EN, 0xFF, 0, Free),
    one("TPS_EXTIM_STAT", 0xE454, 0x07FF_07FF, 0, Flags),
    one("TPS_EXTIM_FCX", 0xE458, 0, 0, ReadOnly),
    many("TR#_EVT", TR0_EVT, 8, 8, 0x181F_B0FF),
    many("TR#_ADR", 0xF004, 8, 8, 0xFFFF_FFFF),
    one("CCTRL", CCTRL, 0x7FF, 0, Free),
    one("CCNT", CCNT, 0xFFFF_FFFF, 0, Free),
    one("ICNT", 0xFC08, 0xFFFF_FFFF, 0, Free),
    one("M1CNT", 0xFC0C, 0xFFFF_FFFF, 0, Free),
    one("M2CNT", 0xFC10, 0xFFFF_FFFF, 0, Free),
    one("M3CNT", M3CNT, 0xFFFF_FFFF, 0, Free),
    one("DBGSR", DBGSR, 0x96, 0, Free),
    one("EXEVT", 0xFD08, 0xFF, 0, Free),
    one("CREVT", 0xFD0C, 0xFF, 0, Free),
    one("SWEVT", 0xFD10, 0xFF, 0, Free),
    one("TRIG_ACC", 0xFD30, 0, 0, ReadOnly),
    unknown("DMS", 0xFD40, 0xFFFF_FFFE),
    unknown("DCX", 0xFD44, 0xFFFF_FFC0),
    unknown("DBGTCR", 0xFD48, 1),
    one("PCXI", PCXI, 0x3FFF_FFFF, 0, Free),
    one("PSW", PSW, 0xFF00_FFFF, 0x0B80, Free),
    one("PC", PC, 0xFFFF_FFFE, 0, Free),
    one("SYSCON", SYSCON, 0x0103_011F, 0, Free),
    one("CPU_ID", CPU_ID, 0, 0, ReadOnly),
    one("CORE_ID", CORE_ID, 0, 0, ReadOnly),
    one("BIV", BIV, 0xFFFF_FFFF, 0, Endinit),
    one("BTV", BTV, 0xFFFF_FFFE, 0xA000_0100, Endinit),
    one("ISP", ISP, 0xFFFF_FFFF, 0x100, Endinit),
    one("ICR", ICR, 0x80FF, 0, Free),
    one("FCX", FCX, 0xF_FFFF, 0, Free),
    one("LCX", LCX, 0xF_FFFF, 0, Free),
    one("CUS_ID", CUS_ID, 0, 0, ReadOnly),
];

/// The register at an offset, with its index in an array.
pub(crate) fn at(offset: u16) -> Option<(&'static Def, u16)> {
    DEFS.iter().find_map(|d| {
        let distance = offset.checked_sub(d.offset)?;
        let index = distance / d.stride;
        (distance % d.stride == 0 && index < d.count).then_some((d, index))
    })
}

impl Def {
    pub fn label(&self, index: u16) -> String {
        self.name.replace('#', &(self.first + index).to_string())
    }
    fn each(&'static self) -> impl Iterator<Item = (String, u16)> {
        (0..self.count).map(|i| (self.label(i), self.offset + i * self.stride))
    }
}

/// Every register with its offset.
pub fn registers() -> impl Iterator<Item = (String, u16)> {
    DEFS.iter().flat_map(Def::each)
}

/// Offset of a register by its name in the device header, in upper or lower case.
pub fn offset_of(name: &str) -> Option<u16> {
    registers()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, offset)| offset)
}
