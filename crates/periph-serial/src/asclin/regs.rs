//! Register offsets and bit fields of ASCLIN.
//! Source: iLLD TC3xx, IfxAsclin_reg.h and IfxAsclin_regdef.h.

pub(super) const IOCR: u32 = 0x04;
pub(super) const TXFIFOCON: u32 = 0x0C;
pub(super) const RXFIFOCON: u32 = 0x10;
pub(super) const BITCON: u32 = 0x14;
pub(super) const FRAMECON: u32 = 0x18;
pub(super) const DATCON: u32 = 0x1C;
pub(super) const BRG: u32 = 0x20;
pub(super) const BRD: u32 = 0x24;
pub(super) const LIN_CON: u32 = 0x28;
pub(super) const LIN_BTIMER: u32 = 0x2C;
pub(super) const LIN_HTIMER: u32 = 0x30;
pub(super) const FLAGS: u32 = 0x34;
pub(super) const FLAGSSET: u32 = 0x38;
pub(super) const FLAGSCLEAR: u32 = 0x3C;
pub(super) const FLAGSENABLE: u32 = 0x40;
pub(super) const TXDATA: u32 = 0x44;
pub(super) const RXDATA: u32 = 0x48;
pub(super) const CSR: u32 = 0x4C;
pub(super) const RXDATAD: u32 = 0x50;

// IOCR
pub(super) const RCPOL: u32 = 1 << 25;
pub(super) const CPOL: u32 = 1 << 26;
pub(super) const SPOL: u32 = 1 << 27;
pub(super) const LB: u32 = 1 << 28;
pub(super) const CTSEN: u32 = 1 << 29;
pub(super) const IOCR_RW: u32 = 0x3E03_03F7;

// TXFIFOCON and RXFIFOCON
pub(super) const FLUSH: u32 = 1;
/// ENO of the transmit FIFO, ENI of the receive FIFO.
pub(super) const OPEN: u32 = 1 << 1;
pub(super) const FIFOCON_RW: u32 = 0xFF2;
pub(super) const BUF: u32 = 1 << 31;

pub(super) const BITCON_RW: u32 = 0x8F0F_0FFF;
pub(super) const SM: u32 = 1 << 31;

// FRAMECON
pub(super) const MSB: u32 = 1 << 28;
pub(super) const CEN: u32 = 1 << 29;
pub(super) const PEN: u32 = 1 << 30;
pub(super) const ODD: u32 = 1 << 31;
pub(super) const FRAMECON_RW: u32 = 0xF003_7FC0;

// DATCON
pub(super) const HO: u32 = 1 << 13;
pub(super) const RM: u32 = 1 << 14;
pub(super) const CSM: u32 = 1 << 15;
pub(super) const DATCON_RW: u32 = 0x00FF_E00F;

pub(super) const BRG_RW: u32 = 0x0FFF_0FFF;

// LIN.CON
pub(super) const CSI: u32 = 1 << 23;
pub(super) const CSEN: u32 = 1 << 25;
pub(super) const MS: u32 = 1 << 26;
pub(super) const ABD: u32 = 1 << 27;

// FLAGS, and the same bits of FLAGSSET, FLAGSCLEAR and FLAGSENABLE
pub(super) const TH: u32 = 1;
pub(super) const TR: u32 = 1 << 1;
pub(super) const RH: u32 = 1 << 2;
pub(super) const RR: u32 = 1 << 3;
pub(super) const FED: u32 = 1 << 5;
pub(super) const RED: u32 = 1 << 6;
pub(super) const TWRQ: u32 = 1 << 13;
pub(super) const THRQ: u32 = 1 << 14;
pub(super) const TRRQ: u32 = 1 << 15;
pub(super) const PE: u32 = 1 << 16;
pub(super) const TC: u32 = 1 << 17;
pub(super) const FE: u32 = 1 << 18;
pub(super) const HT: u32 = 1 << 19;
pub(super) const RT: u32 = 1 << 20;
pub(super) const BD: u32 = 1 << 21;
pub(super) const LP: u32 = 1 << 22;
pub(super) const LC: u32 = 1 << 24;
pub(super) const CE: u32 = 1 << 25;
pub(super) const RFO: u32 = 1 << 26;
pub(super) const RFU: u32 = 1 << 27;
pub(super) const RFL: u32 = 1 << 28;
pub(super) const TFO: u32 = 1 << 30;
pub(super) const TFL: u32 = 1 << 31;
pub(super) const FLAGS_ALL: u32 = 0xDFFF_E06F;
pub(super) const ENABLE_RW: u32 = 0xDFFF_006F;

/// The flags behind each service request.
pub(super) const TX_GROUP: u32 = TH | TR | TFL;
pub(super) const RX_GROUP: u32 = RH | RR | FED | RED | RFL;
pub(super) const ERR_GROUP: u32 = ENABLE_RW & !(TX_GROUP | RX_GROUP);
