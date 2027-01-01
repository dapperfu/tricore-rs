//! Runs instructions by their assembler text, with the encodings that the assembler produced.
#![allow(dead_code)]

use tricore_base::{Env, Flow, Regs, Trap};
use tricore_isa_bits::{decode, execute};
use tricore_memory::Width;

/// Instruction words and their text, from GNU as and objdump 2.40.50 with `-mtc162`. A dash
/// marks a word that objdump rejects or assigns to another instruction group.
const OBJDUMP: &str = include_str!("../data/objdump.txt");

pub fn corpus() -> impl Iterator<Item = (u32, Option<&'static str>)> {
    OBJDUMP.lines().map(|line| {
        let (word, text) = line.split_once('\t').expect("word and text");
        let word = u32::from_str_radix(word, 16).expect("hexadecimal word");
        (word, (text != "-").then_some(text))
    })
}

/// This group never reaches outside the registers.
pub struct NoEnv;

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

pub fn run_word(word: u32, regs: &mut Regs) -> Result<Flow, Trap> {
    let (op, operands) = decode(word).expect("an instruction of this group");
    let len = if word & 1 == 0 { 2 } else { 4 };
    execute(op, &operands, len, regs, &mut NoEnv)
}

pub fn run(text: &str, regs: &mut Regs) -> Result<Flow, Trap> {
    let (word, _) = corpus()
        .find(|(_, t)| *t == Some(text))
        .unwrap_or_else(|| panic!("no encoding for `{text}`"));
    run_word(word, regs)
}

/// Registers with the given data registers set.
pub fn regs(values: &[(usize, u32)]) -> Regs {
    let mut regs = Regs::default();
    for &(n, value) in values {
        regs.d[n] = value;
    }
    regs
}

/// Result in D2 of `<mnemonic> %d2,%d3,%d4`.
pub fn binary(mnemonic: &str, d3: u32, d4: u32) -> u32 {
    let mut r = regs(&[(3, d3), (4, d4)]);
    run(&format!("{mnemonic} %d2,%d3,%d4"), &mut r).unwrap();
    r.d[2]
}

/// Result in D2 of `<mnemonic> %d2,%d3`.
pub fn unary(mnemonic: &str, d3: u32) -> u32 {
    let mut r = regs(&[(3, d3)]);
    run(&format!("{mnemonic} %d2,%d3"), &mut r).unwrap();
    r.d[2]
}

/// C, V, SV, AV and SAV as the top five bits of PSW.
pub fn flags(regs: &Regs) -> u32 {
    regs.psw.0 >> 27
}
