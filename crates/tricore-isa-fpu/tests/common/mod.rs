//! One instruction on a register file without memory.

use tricore_base::{Env, Flow, Operands, Regs, Trap};
use tricore_isa_fpu::{Op, execute, raised};
use tricore_memory::Width;

pub const FS: u32 = 1 << 31;

/// Values of PSW.RM.
pub const NEAREST: u32 = 0;
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const ZERO: u32 = 3;

/// No operation of the group may leave the register file.
struct NoEnv;

impl NoEnv {
    fn refuse<T>() -> Result<T, Trap> {
        Err(Trap::Unsupported("outside the register file".into()))
    }
}

impl Env for NoEnv {
    fn read(&mut self, _: &Regs, _: u32, _: Width) -> Result<u64, Trap> {
        Self::refuse()
    }
    fn write(&mut self, _: &Regs, _: u32, _: Width, _: u64) -> Result<(), Trap> {
        Self::refuse()
    }
    fn modify(&mut self, _: &Regs, _: u32, _: &mut dyn FnMut(u32) -> u32) -> Result<u32, Trap> {
        Self::refuse()
    }
    fn read_context(&mut self, _: u32) -> Result<u32, Trap> {
        Self::refuse()
    }
    fn write_context(&mut self, _: u32, _: u32) -> Result<(), Trap> {
        Self::refuse()
    }
    fn read_csfr(&mut self, _: &Regs, _: u16) -> Result<u32, Trap> {
        Self::refuse()
    }
    fn write_csfr(&mut self, _: &mut Regs, _: u16, _: u32) -> Result<(), Trap> {
        Self::refuse()
    }
}

pub fn step(op: Op, o: &Operands, regs: &mut Regs) {
    assert_eq!(execute(op, o, 4, regs, &mut NoEnv), Ok(Flow::Next));
}

/// Runs an operation with D\[a\], D\[b\] and D\[d\] from clear flags. Returns the result and the
/// raised exceptions, after a check that PSW and `raised` agree about them.
pub fn run(op: Op, rm: u32, [a, b, d]: [u32; 3]) -> (u32, u32) {
    let o = Operands {
        a: 1,
        b: 2,
        d: 3,
        c: 4,
        ..Operands::default()
    };
    let mut regs = Regs::default();
    regs.d[1..4].copy_from_slice(&[a, b, d]);
    regs.psw.0 = rm << 24 | 0xB80;
    let flags = raised(op, &o, &regs);
    step(op, &o, &mut regs);
    let some = if flags == 0 { 0 } else { FS };
    assert_eq!(regs.psw.0, some | flags | rm << 24 | 0xB80);
    (regs.d[4], flags)
}
