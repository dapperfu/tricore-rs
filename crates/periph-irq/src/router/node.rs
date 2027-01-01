//! One service request node: the SRC register.
use crate::reg::Lanes;
use serde::{Deserialize, Serialize};

const SRPN: u32 = 0xFF;
const SRE: u32 = 1 << 10;
const TOS_SHIFT: u32 = 11;
const TOS: u32 = 7 << TOS_SHIFT;
pub const ECC: u32 = 0x1F << 16;
const SRR: u32 = 1 << 24;
const CLRR: u32 = 1 << 25;
const SETR: u32 = 1 << 26;
const IOV: u32 = 1 << 27;
const IOVCLR: u32 = 1 << 28;
const SWS: u32 = 1 << 29;
const SWSCLR: u32 = 1 << 30;

/// Who serves a request: the decoded TOS field.
///
/// Reference: TC37x User's Manual Appendix V2.0.0, 16.4, field TOS; iLLD IfxSrc_cfg_TC39xB.h
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    Cpu(u8),
    Dma,
}

impl Provider {
    pub const fn decode(tos: u8) -> Self {
        match tos {
            0 => Provider::Cpu(0),
            1 => Provider::Dma,
            n => Provider::Cpu(n - 1),
        }
    }
    /// Number of the interrupt control unit, which is the TOS code.
    pub const fn icu(self) -> usize {
        match self {
            Provider::Cpu(0) => 0,
            Provider::Dma => 1,
            Provider::Cpu(n) => n as usize + 1,
        }
    }
}

/// The stored bits of an SRC register. The write-only bits are never set here.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Node(u32);

impl Node {
    pub const fn bits(self) -> u32 {
        self.0
    }
    pub const fn priority(self) -> u8 {
        (self.0 & SRPN) as u8
    }
    pub const fn provider(self) -> Provider {
        Provider::decode(((self.0 & TOS) >> TOS_SHIFT) as u8)
    }
    /// Requested and enabled, so it takes part in arbitration.
    pub const fn active(self) -> bool {
        self.0 & (SRE | SRR) == SRE | SRR
    }
    /// A trigger from hardware or SETR. A second one before service is an overflow.
    #[must_use]
    pub const fn requested(self) -> Self {
        Node(if self.0 & SRR != 0 {
            self.0 | IOV
        } else {
            self.0 | SRR
        })
    }
    #[must_use]
    pub const fn served(self) -> Self {
        Node(self.0 & !SRR)
    }
    /// The manual gives no order for a clear and a set in one write. Clears go first here, so
    /// that an event is not lost.
    #[must_use]
    pub fn written(self, w: Lanes) -> Self {
        let mut n = w.merge(self.0, SRPN | SRE | TOS);
        let (set, clear) = (w.strobe(SETR), w.strobe(CLRR));
        if w.strobe(IOVCLR) {
            n &= !IOV;
        }
        if w.strobe(SWSCLR) {
            n &= !SWS;
        }
        match (set, clear) {
            (true, false) => Node(n | SWS).requested(),
            (false, true) => Node(n & !SRR),
            _ => Node(n),
        }
    }
}
