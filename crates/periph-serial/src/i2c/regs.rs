//! Register offsets and bit fields of I2C.
//! Source: iLLD TC3xx, IfxI2c_reg.h and IfxI2c_regdef.h.

pub(super) const CLC1: u32 = 0x00;
pub(super) const ID: u32 = 0x08;
pub(super) const RUNCTRL: u32 = 0x10;
pub(super) const ENDDCTRL: u32 = 0x14;
pub(super) const FDIVCFG: u32 = 0x18;
pub(super) const FDIVHIGHCFG: u32 = 0x1C;
pub(super) const ADDRCFG: u32 = 0x20;
pub(super) const BUSSTAT: u32 = 0x24;
pub(super) const FIFOCFG: u32 = 0x28;
pub(super) const MRPSCTRL: u32 = 0x2C;
pub(super) const RPSSTAT: u32 = 0x30;
pub(super) const TPSCTRL: u32 = 0x34;
pub(super) const FFSSTAT: u32 = 0x38;
pub(super) const TIMCFG: u32 = 0x40;
pub(super) const ERRIRQSM: u32 = 0x60;
pub(super) const ERRIRQSS: u32 = 0x64;
pub(super) const ERRIRQSC: u32 = 0x68;
pub(super) const PIRQSM: u32 = 0x70;
pub(super) const PIRQSS: u32 = 0x74;
pub(super) const PIRQSC: u32 = 0x78;
pub(super) const RIS: u32 = 0x80;
pub(super) const IMSC: u32 = 0x84;
pub(super) const MIS: u32 = 0x88;
pub(super) const ICR: u32 = 0x8C;
pub(super) const ISR: u32 = 0x90;
pub(super) const TXD: u32 = 0x8000;
pub(super) const RXD: u32 = 0xC000;
pub(super) const CLC: u32 = 0x1_0000;
pub(super) const GPCTL: u32 = 0x1_0008;

/// Where the common bus interface registers are, and where [`crate::bpi::Bpi`] has them.
pub(super) const BUS_INTERFACE: [(u32, u32); 7] = [
    (CLC, 0x00),
    (0x1_0004, 0x08),
    (0x1_000C, 0xFC),
    (0x1_0010, 0xF8),
    (0x1_0014, 0xF4),
    (0x1_0018, 0xF0),
    (0x1_001C, 0xEC),
];

// CLC1
pub(super) const DISR: u32 = 1;
pub(super) const DISS: u32 = 1 << 1;
pub(super) const CLC1_RW: u32 = 0xFF2D;

// ENDDCTRL
pub(super) const SETRSC: u32 = 1;
pub(super) const SETEND: u32 = 1 << 1;

pub(super) const FDIV_RW: u32 = 0x00FF_07FF;
pub(super) const TIMCFG_RW: u32 = 0xFF1F_CFFF;

// ADDRCFG
pub(super) const MNS: u32 = 1 << 19;
pub(super) const SONA: u32 = 1 << 20;
pub(super) const SOPE: u32 = 1 << 21;
pub(super) const ADDRCFG_RW: u32 = 0x003F_03FF;

// FIFOCFG
pub(super) const RXFC: u32 = 1 << 16;
pub(super) const TXFC: u32 = 1 << 17;
pub(super) const CRBC: u32 = 1 << 18;
pub(super) const FIFOCFG_RW: u32 = 0x0007_3333;

/// MRPS and TPS.
pub(super) const SIZE_RW: u32 = 0x3FFF;

// RIS, IMSC, MIS and ICR
pub(super) const LSREQ: u32 = 1;
pub(super) const SREQ: u32 = 1 << 1;
pub(super) const LBREQ: u32 = 1 << 2;
pub(super) const BREQ: u32 = 1 << 3;
pub(super) const REQUESTS: u32 = 0xF;
pub(super) const ERR_INT: u32 = 1 << 4;
pub(super) const P_INT: u32 = 1 << 5;

// ERRIRQSS
pub(super) const RXF_UFL: u32 = 1;
pub(super) const TXF_OFL: u32 = 1 << 3;
pub(super) const ERRORS: u32 = 0xF;

// PIRQSS
pub(super) const AL: u32 = 1 << 3;
pub(super) const NACK: u32 = 1 << 4;
pub(super) const TX_END: u32 = 1 << 5;
pub(super) const RX: u32 = 1 << 6;
pub(super) const PROTOCOL: u32 = 0x7F;
