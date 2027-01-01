//! Register map of one node, and bit field access.

/// Bytes between the register blocks of two nodes.
pub const NODE_SIZE: u32 = 0x400;

/// When software may write a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Free,
    /// Write is ignored unless CCCR.INIT and CCCR.CCE are set.
    Config,
    /// Needs supervisor mode and an open safety ENDINIT.
    Safety,
    /// Status: a write has no effect.
    Status,
    /// The register exists on the device, but not in this model.
    Unmodeled,
}

pub struct Register {
    pub offset: u32,
    pub name: &'static str,
    pub rule: Rule,
    pub mask: u32,
    pub reset: u32,
}

const fn reg(offset: u32, name: &'static str, rule: Rule, mask: u32, reset: u32) -> Register {
    Register {
        offset,
        name,
        rule,
        mask,
        reset,
    }
}

pub const ISREG: u32 = 0x010;
pub const GRINT1: u32 = 0x014;
pub const GRINT2: u32 = 0x018;
pub const NPCR: u32 = 0x040;
pub const DBTP: u32 = 0x10C;
pub const TEST: u32 = 0x110;
pub const CCCR: u32 = 0x118;
pub const NBTP: u32 = 0x11C;
pub const TSCC: u32 = 0x120;
pub const TSCV: u32 = 0x124;
pub const TOCC: u32 = 0x128;
pub const TOCV: u32 = 0x12C;
pub const ECR: u32 = 0x140;
pub const PSR: u32 = 0x144;
pub const TDCR: u32 = 0x148;
pub const IR: u32 = 0x150;
pub const IE: u32 = 0x154;
pub const GFC: u32 = 0x180;
pub const SIDFC: u32 = 0x184;
pub const XIDFC: u32 = 0x188;
pub const XIDAM: u32 = 0x190;
pub const HPMS: u32 = 0x194;
pub const NDAT1: u32 = 0x198;
pub const NDAT2: u32 = 0x19C;
pub const RXF0C: u32 = 0x1A0;
pub const RXF0S: u32 = 0x1A4;
pub const RXF0A: u32 = 0x1A8;
pub const RXBC: u32 = 0x1AC;
pub const RXF1C: u32 = 0x1B0;
pub const RXF1S: u32 = 0x1B4;
pub const RXF1A: u32 = 0x1B8;
pub const RXESC: u32 = 0x1BC;
pub const TXBC: u32 = 0x1C0;
pub const TXFQS: u32 = 0x1C4;
pub const TXESC: u32 = 0x1C8;
pub const TXBRP: u32 = 0x1CC;
pub const TXBAR: u32 = 0x1D0;
pub const TXBCR: u32 = 0x1D4;
pub const TXBTO: u32 = 0x1D8;
pub const TXBCF: u32 = 0x1DC;
pub const TXBTIE: u32 = 0x1E0;
pub const TXBCIE: u32 = 0x1E4;
pub const TXEFC: u32 = 0x1F0;
pub const TXEFS: u32 = 0x1F4;
pub const TXEFA: u32 = 0x1F8;

/// Purpose: Registers of one node with their writable bits, so that access rules are data.
/// Assumptions: The reset values other than zero, the write protection and the set of registers
/// that CCCR.CCE clears are those of the Bosch M_CAN user's manual. That manual and the TC3xx
/// family manual are not available locally.
/// Reference: iLLD Infra/Sfr/TC37x/IfxCan_regdef.h (bit fields), IfxCan_reg.h (addresses)
/// Reference: infineon-aurix-tc37x-usermanual-en.pdf, table 321
pub const REGISTERS: &[Register] = {
    use Rule::*;
    const WORD: u32 = 0xFFFF_FFFF;
    &[
        reg(0x000, "ACCENNODE0", Safety, WORD, WORD),
        reg(0x008, "STARTADR", Free, 0xFFFC, 0),
        reg(0x00C, "ENDADR", Free, 0xFFFC, 0),
        reg(ISREG, "ISREG", Status, 0, 0),
        reg(GRINT1, "GRINT1", Free, WORD, 0),
        reg(GRINT2, "GRINT2", Free, WORD, 0),
        reg(0x020, "NTCCR", Unmodeled, 0x001C_CF00, 0),
        reg(0x024, "NTATTR", Unmodeled, 0x01FF_FFFF, 0),
        reg(0x028, "NTBTTR", Unmodeled, 0x01FF_FFFF, 0),
        reg(0x02C, "NTCTTR", Unmodeled, 0x01FF_FFFF, 0),
        reg(0x030, "NTRTR", Unmodeled, 0x00C0_FFFF, 0),
        reg(NPCR, "NPCR", Free, 0x307, 0),
        reg(0x104, "ENDN", Status, 0, 0x8765_4321),
        reg(DBTP, "DBTP", Config, 0x009F_1FFF, 0x0000_0A33),
        reg(TEST, "TEST", Config, 0x70, 0),
        reg(0x114, "RWD", Config, 0xFF, 0),
        reg(CCCR, "CCCR", Free, 0xF3FF, 1),
        reg(NBTP, "NBTP", Config, 0xFFFF_FF7F, 0x0600_0A03),
        reg(TSCC, "TSCC", Config, 0x000F_0003, 0),
        reg(TSCV, "TSCV", Free, 0, 0),
        reg(TOCC, "TOCC", Config, 0xFFFF_0007, 0xFFFF_0000),
        reg(TOCV, "TOCV", Free, 0, 0xFFFF),
        reg(ECR, "ECR", Status, 0, 0),
        reg(PSR, "PSR", Status, 0, 0x707),
        reg(TDCR, "TDCR", Config, 0x7F7F, 0),
        reg(IR, "IR", Free, 0, 0),
        reg(IE, "IE", Free, 0x3FCF_FFFF, 0),
        reg(GFC, "GFC", Config, 0x3F, 0),
        reg(SIDFC, "SIDFC", Config, 0x00FF_FFFC, 0),
        reg(XIDFC, "XIDFC", Config, 0x007F_FFFC, 0),
        reg(XIDAM, "XIDAM", Config, 0x1FFF_FFFF, 0x1FFF_FFFF),
        reg(HPMS, "HPMS", Status, 0, 0),
        reg(NDAT1, "NDAT1", Free, 0, 0),
        reg(NDAT2, "NDAT2", Free, 0, 0),
        reg(RXF0C, "RXF0C", Config, 0xFF7F_FFFC, 0),
        reg(RXF0S, "RXF0S", Status, 0, 0),
        reg(RXF0A, "RXF0A", Free, 0x3F, 0),
        reg(RXBC, "RXBC", Config, 0xFFFC, 0),
        reg(RXF1C, "RXF1C", Config, 0xFF7F_FFFC, 0),
        reg(RXF1S, "RXF1S", Status, 0, 0),
        reg(RXF1A, "RXF1A", Free, 0x3F, 0),
        reg(RXESC, "RXESC", Config, 0x777, 0),
        reg(TXBC, "TXBC", Config, 0x7F3F_FFFC, 0),
        reg(TXFQS, "TXFQS", Status, 0, 0),
        reg(TXESC, "TXESC", Config, 0x7, 0),
        reg(TXBRP, "TXBRP", Status, 0, 0),
        reg(TXBAR, "TXBAR", Free, 0, 0),
        reg(TXBCR, "TXBCR", Free, 0, 0),
        reg(TXBTO, "TXBTO", Status, 0, 0),
        reg(TXBCF, "TXBCF", Status, 0, 0),
        reg(TXBTIE, "TXBTIE", Free, WORD, 0),
        reg(TXBCIE, "TXBCIE", Free, WORD, 0),
        reg(TXEFC, "TXEFC", Config, 0x3F3F_FFFC, 0),
        reg(TXEFS, "TXEFS", Status, 0, 0),
        reg(TXEFA, "TXEFA", Free, 0x1F, 0),
    ]
};

/// TTCAN registers of node 0 of CAN0, without a model.
pub const TTCAN: &[(u32, &str)] = &[
    (0x0F0, "TTCR"),
    (0x200, "TTTMC"),
    (0x204, "TTRMC"),
    (0x208, "TTOCF"),
    (0x20C, "TTMLM"),
    (0x210, "TURCF"),
    (0x214, "TTOCN"),
    (0x218, "TTGTP"),
    (0x21C, "TTTMK"),
    (0x220, "TTIR"),
    (0x224, "TTIE"),
    (0x22C, "TTOST"),
    (0x230, "TURNA"),
    (0x234, "TTLGT"),
    (0x238, "TTCTC"),
    (0x23C, "TTCPT"),
    (0x240, "TTCSM"),
];

pub fn find(offset: u32) -> Option<&'static Register> {
    let i = REGISTERS.binary_search_by_key(&offset, |r| r.offset).ok()?;
    REGISTERS.get(i)
}

/// `width` bits of `word` from bit `low`.
pub fn bits(word: u32, low: u32, width: u32) -> u32 {
    word >> low & ((1 << width) - 1)
}
pub fn bit(word: u32, n: u32) -> bool {
    word >> n & 1 != 0
}
pub fn merge(old: u32, new: u32, mask: u32) -> u32 {
    old & !mask | new & mask
}

/// Flags of IR and IE.
pub mod ir {
    /// New message in receive FIFO 0. FIFO 1 has its flags four bits higher.
    pub const RF0N: u32 = 1 << 0;
    pub const RF0W: u32 = 1 << 1;
    pub const RF0F: u32 = 1 << 2;
    pub const RF0L: u32 = 1 << 3;
    pub const HPM: u32 = 1 << 8;
    pub const TC: u32 = 1 << 9;
    pub const TCF: u32 = 1 << 10;
    pub const TFE: u32 = 1 << 11;
    pub const TEFN: u32 = 1 << 12;
    pub const TEFW: u32 = 1 << 13;
    pub const TEFF: u32 = 1 << 14;
    pub const TEFL: u32 = 1 << 15;
    pub const TSW: u32 = 1 << 16;
    pub const TOO: u32 = 1 << 18;
    pub const DRX: u32 = 1 << 19;
    pub const ELO: u32 = 1 << 22;
    pub const EP: u32 = 1 << 23;
    pub const EW: u32 = 1 << 24;
    pub const BO: u32 = 1 << 25;
    pub const PEA: u32 = 1 << 27;
    pub const PED: u32 = 1 << 28;
    pub const ALL: u32 = 0x3FCF_FFFF;

    /// Flags of each interrupt group: its bit in ISREG, register GRINT1 or GRINT2, field.
    ///
    /// Reference: iLLD IfxCan_Node_setInterruptLine, IfxCan_regdef.h (ISREG, GRINT1, GRINT2)
    pub const GROUPS: [(u32, u32, u32, u32); 16] = [
        (DRX, 0, super::GRINT2, 0),
        (RF0F << 4, 1, super::GRINT2, 4),
        (RF0F, 2, super::GRINT2, 8),
        (RF0N << 4, 3, super::GRINT2, 12),
        (RF0N, 4, super::GRINT2, 16),
        (TOO, 5, super::GRINT2, 20),
        (TFE, 6, super::GRINT2, 24),
        (TC | TCF, 7, super::GRINT2, 28),
        (TEFN | TEFF, 8, super::GRINT1, 0),
        (HPM, 9, super::GRINT1, 4),
        (RF0W | RF0W << 4 | TEFW, 10, super::GRINT1, 8),
        (
            RF0L | RF0L << 4 | TEFL | TSW | EP | EW,
            11,
            super::GRINT1,
            12,
        ),
        // Message RAM access failure, bit errors and watchdog.
        (1 << 17 | 3 << 20 | 1 << 26, 12, super::GRINT1, 16),
        (ELO, 13, super::GRINT1, 20),
        (BO, 14, super::GRINT1, 24),
        (PEA | PED | 1 << 29, 15, super::GRINT1, 28),
    ];
}
