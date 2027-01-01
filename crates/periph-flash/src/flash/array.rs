//! The flash banks, and how the command interpreter changes them.
//!
//! The DMU model does not own the flash content. When an operation reaches its end, the model
//! sends one [`ArrayRequest`] in `Effect::Frame` on [`ARRAY_CHANNEL`]. The device decodes it,
//! applies it to its memory with [`ArrayRequest::apply`], and answers at the same simulated
//! time with `frame(ARRAY_CHANNEL, reply.encode())`. The bank stays busy until the answer
//! comes, so the guest never sees a finished operation with old content.
//!
//! Addresses are in the non-cached segment A. Erased cells read 0 and programming sets bits.
use serde::{Deserialize, Serialize};
use tricore_memory::{Memory, MemoryError, Width};

/// Channel of the requests and of their replies.
pub const ARRAY_CHANNEL: u16 = 0;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArrayRequest {
    /// Set the bits of `data` in whole pages. With `once`, only if all pages are erased.
    Program {
        addr: u32,
        data: Vec<u8>,
        once: bool,
    },
    /// Set whole sectors to 0.
    Erase { addr: u32, len: u32 },
    /// Report whether the range is erased.
    VerifyErased { addr: u32, len: u32 },
    /// An operation failed or a reset stopped it. The cells have no defined content, and a read
    /// should fail with a data error until the next erase. No reply is expected.
    Spoil { addr: u32, len: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArrayReply {
    Done,
    /// The range holds a 1. A program request with `once` changed nothing.
    NotErased,
    /// The array could not do it. The model reports an operation error.
    Failed,
}

/// Flash content by system address.
pub trait FlashArray {
    fn is_erased(&self, addr: u32, len: u32) -> Result<bool, MemoryError>;
    fn program(&mut self, addr: u32, data: &[u8]) -> Result<(), MemoryError>;
    fn erase(&mut self, addr: u32, len: u32) -> Result<(), MemoryError>;
    fn spoil(&mut self, addr: u32, len: u32) -> Result<(), MemoryError>;
}

impl FlashArray for Memory {
    fn is_erased(&self, addr: u32, len: u32) -> Result<bool, MemoryError> {
        let mut erased = true;
        for at in (0..len).step_by(8) {
            let at = addr.wrapping_add(at);
            let data = self
                .peek(at, Width::Double)
                .ok_or(MemoryError::OutOfRange { addr: at, len: 8 })?;
            erased &= data == 0;
        }
        Ok(erased)
    }
    fn program(&mut self, addr: u32, data: &[u8]) -> Result<(), MemoryError> {
        Memory::program(self, addr, data)
    }
    fn erase(&mut self, addr: u32, len: u32) -> Result<(), MemoryError> {
        Memory::erase(self, addr, len)
    }
    fn spoil(&mut self, addr: u32, len: u32) -> Result<(), MemoryError> {
        self.inject_error(addr, len)
    }
}

impl ArrayRequest {
    pub(super) fn encode(&self) -> Vec<u8> {
        postcard::to_allocvec(self).unwrap_or_default()
    }
    /// `None` when the bytes are no request.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        postcard::from_bytes(bytes).ok()
    }
    /// The first address, which selects the memory.
    pub fn addr(&self) -> u32 {
        match *self {
            ArrayRequest::Program { addr, .. }
            | ArrayRequest::Erase { addr, .. }
            | ArrayRequest::VerifyErased { addr, .. }
            | ArrayRequest::Spoil { addr, .. } => addr,
        }
    }

    pub fn apply(&self, array: &mut impl FlashArray) -> ArrayReply {
        match self.attempt(array) {
            Ok(true) => ArrayReply::Done,
            Ok(false) => ArrayReply::NotErased,
            Err(_) => ArrayReply::Failed,
        }
    }

    fn attempt(&self, array: &mut impl FlashArray) -> Result<bool, MemoryError> {
        match self {
            ArrayRequest::Program { addr, data, once } => {
                if *once && !array.is_erased(*addr, data.len() as u32)? {
                    return Ok(false);
                }
                array.program(*addr, data)?;
            }
            ArrayRequest::Erase { addr, len } => array.erase(*addr, *len)?,
            ArrayRequest::VerifyErased { addr, len } => return array.is_erased(*addr, *len),
            ArrayRequest::Spoil { addr, len } => array.spoil(*addr, *len)?,
        }
        Ok(true)
    }
}

impl ArrayReply {
    pub fn encode(self) -> Vec<u8> {
        postcard::to_allocvec(&self).unwrap_or_default()
    }
    pub(super) fn decode(bytes: &[u8]) -> Option<Self> {
        postcard::from_bytes(bytes).ok()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Technology {
    Program,
    Data,
}

/// One bank as the command interpreter sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bank {
    pub start: u32,
    pub size: u32,
    pub technology: Technology,
    /// Bit in HF_STATUS. For program flash it is the bank number plus 2.
    pub busy_bit: u32,
}

/// Program flash commands stay inside one physical sector.
const PHYSICAL_SECTOR: u32 = 1 << 20;

impl Technology {
    pub const fn page(self) -> u32 {
        match self {
            Technology::Program => 32,
            Technology::Data => 8,
        }
    }
    pub const fn burst(self) -> u32 {
        match self {
            Technology::Program => 256,
            Technology::Data => 32,
        }
    }
    pub const fn sector(self) -> u32 {
        match self {
            Technology::Program => 16 << 10,
            Technology::Data => 4 << 10,
        }
    }
    pub const fn wordline(self) -> u32 {
        match self {
            Technology::Program => 1024,
            Technology::Data => 512,
        }
    }
    /// Largest range of one erase command.
    const fn erase_limit(self) -> u32 {
        match self {
            Technology::Program => 512 << 10,
            Technology::Data => 256 << 10,
        }
    }
}

impl Bank {
    /// Whether an erase or verify command may name this range.
    pub(super) fn accepts(&self, addr: u32, len: u32) -> bool {
        let first = addr - self.start;
        let fits = len != 0 && len <= self.technology.erase_limit() && len <= self.size - first;
        let split = self.technology == Technology::Program
            && first / PHYSICAL_SECTOR != (first + len.max(1) - 1) / PHYSICAL_SECTOR;
        fits && !split
    }
}

const fn program(number: u32, size: u32) -> Bank {
    Bank {
        start: 0xA000_0000 + number * 0x30_0000,
        size,
        technology: Technology::Program,
        busy_bit: number + 2,
    }
}
const fn data(start: u32, size_kb: u32, busy_bit: u32) -> Bank {
    Bank {
        start,
        size: size_kb << 10,
        technology: Technology::Data,
        busy_bit,
    }
}

const DATA1: Bank = data(0xAFC0_0000, 128, 1);
pub const TC33X_BANKS: &[Bank] = &[data(0xAF00_0000, 128, 0), DATA1, program(0, 0x20_0000)];
pub const TC36X_BANKS: &[Bank] = &[
    data(0xAF00_0000, 128, 0),
    DATA1,
    program(0, 0x20_0000),
    program(1, 0x20_0000),
];
pub const TC37X_BANKS: &[Bank] = &[
    data(0xAF00_0000, 256, 0),
    DATA1,
    program(0, 0x30_0000),
    program(1, 0x30_0000),
];
pub const TC38X_BANKS: &[Bank] = &[
    data(0xAF00_0000, 512, 0),
    DATA1,
    program(0, 0x30_0000),
    program(1, 0x30_0000),
    program(2, 0x30_0000),
    program(3, 0x10_0000),
];
pub const TC39X_BANKS: &[Bank] = &[
    data(0xAF00_0000, 1024, 0),
    DATA1,
    program(0, 0x30_0000),
    program(1, 0x30_0000),
    program(2, 0x30_0000),
    program(3, 0x30_0000),
    program(4, 0x30_0000),
    program(5, 0x10_0000),
];

/// Durations in microseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    pub page: u32,
    pub burst: u32,
    /// Extra time of a "once" command.
    pub once: u32,
    pub erase: u32,
    pub verify_page: u32,
    pub verify_wordline: u32,
    /// For each sector.
    pub verify_sector: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    pub program: Times,
    pub data: Times,
    pub suspend: u32,
}

impl Timing {
    /// The maximum times of the TC37x data sheet, table 3-65: 5 V programming, below 1000
    /// cycles, single-ended data flash. A device may pass shorter times for faster tests.
    pub const DATA_SHEET: Timing = Timing {
        program: Times {
            page: 80,
            burst: 220,
            once: 20,
            erase: 500_000,
            verify_page: 10,
            verify_wordline: 30,
            verify_sector: 360,
        },
        data: Times {
            page: 75,
            burst: 140,
            once: 20,
            erase: 500_000,
            verify_page: 10,
            verify_wordline: 50,
            verify_sector: 360,
        },
        suspend: 120,
    };
    pub(super) fn of(&self, technology: Technology) -> &Times {
        match technology {
            Technology::Program => &self.program,
            Technology::Data => &self.data,
        }
    }
}
