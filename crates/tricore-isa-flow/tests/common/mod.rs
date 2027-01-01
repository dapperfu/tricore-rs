//! Array-backed environment and a small way to run instruction words.
#![allow(dead_code)]
use std::collections::BTreeMap;
use tricore_base::{Env, Flow, Icr, Psw, Regs, Trap, TrapClass};
use tricore_isa_flow::{decode, execute};
use tricore_memory::Width;

pub const CODE: u32 = 0x8000_1000;
pub const BTV: u32 = 0x8010_0000;
pub const BIV: u32 = 0x8020_0000;
pub const ISP: u32 = 0x7000_8000;

/// Words by address. Absent words read as zero.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Memory {
    pub words: BTreeMap<u32, u32>,
    pub csfr: BTreeMap<u16, u32>,
    /// Number of context writes that still succeed before one fails.
    pub writes_left: Option<u32>,
}

impl Memory {
    pub fn word(&self, addr: u32) -> u32 {
        self.words.get(&addr).copied().unwrap_or(0)
    }
}

impl Env for Memory {
    fn read(&mut self, _: &Regs, addr: u32, width: Width) -> Result<u64, Trap> {
        assert_eq!(width, Width::Word);
        if addr & 3 != 0 {
            return Err(Trap::ALN);
        }
        Ok(self.word(addr).into())
    }
    fn write(&mut self, _: &Regs, addr: u32, width: Width, data: u64) -> Result<(), Trap> {
        assert_eq!(width, Width::Word);
        if addr & 3 != 0 {
            return Err(Trap::ALN);
        }
        self.words.insert(addr, data as u32);
        Ok(())
    }
    fn modify(&mut self, _: &Regs, _: u32, _: &mut dyn FnMut(u32) -> u32) -> Result<u32, Trap> {
        unreachable!("no instruction of this group")
    }
    fn read_context(&mut self, addr: u32) -> Result<u32, Trap> {
        Ok(self.word(addr))
    }
    fn write_context(&mut self, addr: u32, data: u32) -> Result<(), Trap> {
        match &mut self.writes_left {
            // One failure, so that a repair of the list can succeed.
            Some(0) => {
                self.writes_left = None;
                return Err(trap(4));
            }
            Some(n) => *n -= 1,
            None => {}
        }
        self.words.insert(addr, data);
        Ok(())
    }
    fn read_csfr(&mut self, _: &Regs, offset: u16) -> Result<u32, Trap> {
        Ok(self.csfr.get(&offset).copied().unwrap_or(0))
    }
    fn write_csfr(&mut self, _: &mut Regs, offset: u16, data: u32) -> Result<(), Trap> {
        self.csfr.insert(offset, data);
        Ok(())
    }
}

/// Context trap with the given TIN.
pub fn trap(tin: u8) -> Trap {
    Trap::new(TrapClass::Context, tin)
}

/// Registers with distinct values, and `areas` free save areas at 0x70000040 and up. LCX is the
/// last area.
pub fn machine(areas: u32) -> (Regs, Memory) {
    let mut memory = Memory::default();
    for i in 1..=areas {
        let next = if i == areas { 0 } else { 0x7_0000 | (i + 1) };
        memory.words.insert(0x7000_0000 + i * 64, next);
    }
    let regs = Regs {
        d: std::array::from_fn(|i| 0xD000_0000 + i as u32),
        a: std::array::from_fn(|i| 0xA000_0000 + 0x10 * i as u32),
        pc: CODE,
        psw: Psw::RESET,
        icr: Icr(0x0000_8005),
        fcx: if areas == 0 { 0 } else { 0x7_0001 },
        lcx: 0x7_0000 | areas,
        isp: ISP,
        biv: BIV,
        btv: BTV,
        ..Regs::default()
    };
    (regs, memory)
}

/// Executes one word at `regs.pc` and moves the PC as the core does.
pub fn step(word: u32, regs: &mut Regs, memory: &mut Memory) -> Result<Flow, Trap> {
    let (op, o) = decode(word).expect("instruction of this group");
    let len = if word & 1 == 0 { 2 } else { 4 };
    let flow = execute(op, &o, len, regs, memory)?;
    regs.pc = match flow {
        Flow::Jump(target) => target,
        _ => regs.pc + len,
    };
    Ok(flow)
}
