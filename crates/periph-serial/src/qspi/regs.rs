//! Register offsets and bit fields of QSPI.
//! Source: iLLD TC3xx, IfxQspi_reg.h and IfxQspi_regdef.h.

use crate::regs::field;

pub(super) const PISEL: u32 = 0x04;
pub(super) const GLOBALCON: u32 = 0x10;
pub(super) const GLOBALCON1: u32 = 0x14;
pub(super) const BACON: u32 = 0x18;
pub(super) const ECON0: u32 = 0x20;
pub(super) const ECON7: u32 = 0x3C;
pub(super) const STATUS: u32 = 0x40;
pub(super) const STATUS1: u32 = 0x44;
pub(super) const SSOC: u32 = 0x48;
pub(super) const FLAGSCLEAR: u32 = 0x54;
pub(super) const XXLCON: u32 = 0x58;
pub(super) const MIXENTRY: u32 = 0x5C;
pub(super) const BACONENTRY: u32 = 0x60;
pub(super) const DATAENTRY0: u32 = 0x64;
pub(super) const DATAENTRY7: u32 = 0x80;
pub(super) const RXEXIT: u32 = 0x90;
pub(super) const RXEXITD: u32 = 0x94;
pub(super) const CAPCON: u32 = 0xA0;
pub(super) const MC: u32 = 0xA4;
pub(super) const MCCON: u32 = 0xA8;

pub(super) const PISEL_RW: u32 = 0x7777;

// GLOBALCON
pub(super) const SI: u32 = 1 << 9;
pub(super) const LB: u32 = 1 << 14;
pub(super) const DEL0: u32 = 1 << 15;
pub(super) const SRF: u32 = 1 << 21;
pub(super) const STIP: u32 = 1 << 22;
pub(super) const EN: u32 = 1 << 24;
pub(super) const AREN: u32 = 1 << 27;
pub(super) const RESET_MACHINE: u32 = 1 << 30;
pub(super) const RESET_REGISTERS: u32 = 1 << 31;
pub(super) const GLOBALCON_RW: u32 = 0x2F7F_FEFF;

// GLOBALCON1
pub(super) const GLOBALCON1_RW: u32 = 0x3FFF_9FFF;

// STATUS and FLAGSCLEAR
pub(super) const E_PARITY: u32 = 1;
pub(super) const E_CONFIG: u32 = 1 << 1;
pub(super) const E_TX_OVERFLOW: u32 = 1 << 3;
pub(super) const E_TX_UNDERFLOW: u32 = 1 << 4;
pub(super) const E_RX_OVERFLOW: u32 = 1 << 5;
pub(super) const E_RX_UNDERFLOW: u32 = 1 << 6;
pub(super) const E_EXPECT: u32 = 1 << 7;
pub(super) const E_SLSI: u32 = 1 << 8;
pub(super) const ERRORS: u32 = 0x1FF;
pub(super) const TXF: u32 = 1 << 9;
pub(super) const RXF: u32 = 1 << 10;
pub(super) const PT1F: u32 = 1 << 11;
pub(super) const PT2F: u32 = 1 << 12;
pub(super) const USRF: u32 = 1 << 15;

/// Basic configuration: one frame or block.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Bacon(pub u32);

impl Bacon {
    pub fn last(self) -> bool {
        self.0 & 1 != 0
    }
    /// 4^PRE * (LEN + 1) cycles of the module clock.
    fn delay(self, lsb: u32) -> u64 {
        (u64::from(field(self.0, lsb + 3, 3)) + 1) << (2 * field(self.0, lsb, 3))
    }
    pub fn idle(self) -> u64 {
        self.delay(1)
    }
    pub fn lead(self) -> u64 {
        self.delay(7)
    }
    pub fn trail(self) -> u64 {
        self.delay(13)
    }
    pub fn odd_parity(self) -> bool {
        self.0 & 1 << 19 != 0
    }
    pub fn user_interrupt(self) -> bool {
        self.0 & 1 << 20 != 0
    }
    pub fn msb_first(self) -> bool {
        self.0 & 1 << 21 != 0
    }
    /// Bits of the block. A byte count of one takes the length from XXLCON.
    pub fn bits(self, xxlcon: u32) -> u32 {
        let length = field(self.0, 23, 5);
        match (self.0 & 1 << 22 != 0, length) {
            (false, _) => length + 1,
            (true, 0) => (field(xxlcon, 0, 16) + 1) * 8,
            (true, _) => (length + 1) * 8,
        }
    }
    pub fn channel(self) -> u32 {
        field(self.0, 28, 4)
    }
}

/// Extended configuration: the shape of the clock.
#[derive(Clone, Copy, Debug)]
pub(super) struct Econ(pub u32);

impl Econ {
    pub fn shift_on_leading(self) -> bool {
        self.0 & 1 << 12 != 0
    }
    pub fn idle_high(self) -> bool {
        self.0 & 1 << 13 != 0
    }
    pub fn parity(self) -> bool {
        self.0 & 1 << 14 != 0
    }
    /// Length of one time quantum and of the segments A, B and C, in quanta.
    pub fn segments(self) -> (u64, [u64; 3]) {
        let f = |lsb, bits| u64::from(field(self.0, lsb, bits));
        (f(0, 6) + 1, [f(6, 2) + 1, f(8, 2), f(10, 2)])
    }
}
