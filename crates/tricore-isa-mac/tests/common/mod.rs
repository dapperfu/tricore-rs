use std::collections::BTreeMap;
use tricore_base::{Env, Flow, Operands, Regs, Trap};
use tricore_isa_mac::{Op, decode, disassemble, execute};
use tricore_memory::Width;

/// Multiply operations do not reach outside the registers.
struct NoEnv;

impl Env for NoEnv {
    fn read(&mut self, _: &Regs, _: u32, _: Width) -> Result<u64, Trap> {
        unreachable!()
    }
    fn write(&mut self, _: &Regs, _: u32, _: Width, _: u64) -> Result<(), Trap> {
        unreachable!()
    }
    fn modify(&mut self, _: &Regs, _: u32, _: &mut dyn FnMut(u32) -> u32) -> Result<u32, Trap> {
        unreachable!()
    }
    fn read_context(&mut self, _: u32) -> Result<u32, Trap> {
        unreachable!()
    }
    fn write_context(&mut self, _: u32, _: u32) -> Result<(), Trap> {
        unreachable!()
    }
    fn read_csfr(&mut self, _: &Regs, _: u16) -> Result<u32, Trap> {
        unreachable!()
    }
    fn write_csfr(&mut self, _: &mut Regs, _: u16, _: u32) -> Result<(), Trap> {
        unreachable!()
    }
}

pub fn run(op: Op, operands: &Operands, regs: &mut Regs) -> Result<Flow, Trap> {
    execute(op, operands, 4, regs, &mut NoEnv)
}

/// All register operations by their text, with the destination in D0 or E0, the accumulator in
/// D2 or E2 and the factors in D4 and D5.
pub fn operations() -> BTreeMap<String, (Op, Operands)> {
    let mut operations = BTreeMap::new();
    for opcode in [
        0x03, 0x23, 0x43, 0x63, 0x73, 0x83, 0x93, 0xA3, 0xB3, 0xC3, 0xE3,
    ] {
        let accumulator = match opcode {
            0x73 | 0x93 | 0xB3 => 0,
            _ => 2 << 24,
        };
        for secondary in 0..0x100 {
            if let Some((op, operands)) = decode(accumulator | secondary << 16 | 0x5400 | opcode) {
                operations.insert(disassemble(op, &operands, 0), (op, operands));
            }
        }
    }
    operations
}

/// Registers with the accumulator in E2 and the factors in D4 and D5.
pub fn registers(accumulator: u64, a: u32, b: u32) -> Regs {
    let mut regs = Regs::default();
    regs.set_e(2, accumulator);
    regs.d[4] = a;
    regs.d[5] = b;
    regs
}
