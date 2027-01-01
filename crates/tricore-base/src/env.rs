use crate::Regs;
use serde::{Deserialize, Serialize};
use tricore_memory::{BusError, Width};

/// Trap classes of TC1.6.2, by class number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrapClass {
    Mmu = 0,
    Protection = 1,
    Instruction = 2,
    Context = 3,
    Bus = 4,
    Assertion = 5,
    SystemCall = 6,
    Nmi = 7,
}

/// Why an instruction did not complete normally.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trap {
    /// A hardware trap. `next` tells that the return address is the following instruction, as
    /// for SYSCALL, and not the instruction itself.
    Hardware {
        class: TrapClass,
        tin: u8,
        next: bool,
    },
    /// Something the emulator does not model. It stops the run and never reaches the guest.
    Unsupported(String),
    /// An unsupported register or memory behavior, with its address.
    Bus(BusError),
}

impl Trap {
    pub const fn new(class: TrapClass, tin: u8) -> Self {
        Trap::Hardware {
            class,
            tin,
            next: false,
        }
    }
    pub const fn after(class: TrapClass, tin: u8) -> Self {
        Trap::Hardware {
            class,
            tin,
            next: true,
        }
    }
    /// Illegal opcode.
    pub const IOPC: Self = Self::new(TrapClass::Instruction, 1);
    /// Unimplemented opcode.
    pub const UOPC: Self = Self::new(TrapClass::Instruction, 2);
    /// Invalid operand, such as an odd register for a pair.
    pub const OPD: Self = Self::new(TrapClass::Instruction, 3);
    /// Data address alignment.
    pub const ALN: Self = Self::new(TrapClass::Instruction, 4);
    /// Privileged instruction.
    pub const PRIV: Self = Self::new(TrapClass::Protection, 1);
    /// Write to a global register without permission.
    pub const GRWP: Self = Self::new(TrapClass::Protection, 7);
}

/// What the core does after an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Flow {
    Next,
    Jump(u32),
    /// WAIT: continue after an interrupt, at the following instruction.
    Wait,
    /// DEBUG with debug mode enabled, or a software breakpoint.
    Debug,
}

/// Decoded operand fields. Each group documents which ones an operation uses.
///
/// `a`, `b`, `c`, `d` are the register fields S1, S2, D and S3 of the 32-bit formats. Implicit
/// registers of 16-bit formats (D15, A10, A15) are filled in by the decoder, so execution does
/// not depend on the instruction length. `imm` is already extended and scaled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Operands {
    pub a: u8,
    pub b: u8,
    pub c: u8,
    pub d: u8,
    /// Scale or the Q format shift.
    pub n: u8,
    pub pos: u8,
    pub width: u8,
    pub imm: i32,
}

/// Sign-extends the low `bits` bits.
pub const fn sext(value: u32, bits: u32) -> i32 {
    (value << (32 - bits)) as i32 >> (32 - bits)
}

/// What an instruction can reach outside the general registers. The core implements it with
/// its protection, alignment and trap rules; tests implement it with an array.
pub trait Env {
    /// Zero-extended little-endian data. Alignment and protection are checked here.
    fn read(&mut self, regs: &Regs, addr: u32, width: Width) -> Result<u64, Trap>;
    fn write(&mut self, regs: &Regs, addr: u32, width: Width, data: u64) -> Result<(), Trap>;
    /// Atomic read-modify-write of a word. Returns the old value.
    fn modify(
        &mut self,
        regs: &Regs,
        addr: u32,
        f: &mut dyn FnMut(u32) -> u32,
    ) -> Result<u32, Trap>;
    /// A word of a context save area. Failures are context traps and not data traps.
    fn read_context(&mut self, addr: u32) -> Result<u32, Trap>;
    fn write_context(&mut self, addr: u32, data: u32) -> Result<(), Trap>;
    /// Purpose: Move a whole context save area at once. `None` or `false` means that nothing was
    /// done and that the words have to go one by one.
    /// Requirements: None
    /// Plans: 38@plans/20270101_152202_faster-cpu-execution.md
    fn read_context_area(&mut self, _addr: u32) -> Option<[u8; 64]> {
        None
    }
    fn write_context_area(&mut self, _addr: u32, _data: &[u8; 64]) -> bool {
        false
    }
    /// MFCR, by CSFR offset. It includes the registers that `regs` holds.
    fn read_csfr(&mut self, regs: &Regs, offset: u16) -> Result<u32, Trap>;
    /// MTCR, by CSFR offset. The privilege check is the instruction's.
    fn write_csfr(&mut self, regs: &mut Regs, offset: u16, data: u32) -> Result<(), Trap>;
}
