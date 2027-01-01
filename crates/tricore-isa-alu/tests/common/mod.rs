use tricore_base::{Env, Flow, Regs, Trap};
use tricore_isa_alu::{decode, execute};
use tricore_memory::Width;

/// This group must never leave the registers.
pub struct NoEnv;

fn refused<T>() -> Result<T, Trap> {
    Err(Trap::Unsupported("access outside the registers".into()))
}

impl Env for NoEnv {
    fn read(&mut self, _: &Regs, _: u32, _: Width) -> Result<u64, Trap> {
        refused()
    }
    fn write(&mut self, _: &Regs, _: u32, _: Width, _: u64) -> Result<(), Trap> {
        refused()
    }
    fn modify(&mut self, _: &Regs, _: u32, _: &mut dyn FnMut(u32) -> u32) -> Result<u32, Trap> {
        refused()
    }
    fn read_context(&mut self, _: u32) -> Result<u32, Trap> {
        refused()
    }
    fn write_context(&mut self, _: u32, _: u32) -> Result<(), Trap> {
        refused()
    }
    fn read_csfr(&mut self, _: &Regs, _: u16) -> Result<u32, Trap> {
        refused()
    }
    fn write_csfr(&mut self, _: &mut Regs, _: u16, _: u32) -> Result<(), Trap> {
        refused()
    }
}

/// Decodes and executes one word.
pub fn run(word: u32, regs: &mut Regs) -> Result<(), Trap> {
    let (op, o) = decode(word).expect("a word of this group");
    let len = if word & 1 == 0 { 2 } else { 4 };
    let flow = execute(op, &o, len, regs, &mut NoEnv)?;
    assert_eq!(flow, Flow::Next);
    Ok(())
}
