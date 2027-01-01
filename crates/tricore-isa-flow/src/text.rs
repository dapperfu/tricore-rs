//! Disassembler.
use crate::{Cond, Op, csfr};
use std::fmt;
use tricore_base::{Operands, sext};

/// A10 is printed as the stack pointer.
struct AddressRegister(u8);

impl fmt::Display for AddressRegister {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            10 => f.write_str("%sp"),
            n => write!(f, "%a{n}"),
        }
    }
}

const fn condition(c: Cond) -> &'static str {
    match c {
        Cond::Eq => "jeq",
        Cond::Ne => "jne",
        Cond::Ge => "jge",
        Cond::GeU => "jge.u",
        Cond::Lt => "jlt",
        Cond::LtU => "jlt.u",
        Cond::NeInc => "jnei",
        Cond::NeDec => "jned",
    }
}

fn special(offset: i32) -> String {
    match u16::try_from(offset).ok().and_then(csfr::name) {
        Some(name) => format!("${name}"),
        None => format!("$0x{offset:04x} (unknown SFR)"),
    }
}

pub(crate) fn disassemble(op: Op, o: &Operands, pc: u32) -> String {
    let (a, b, pos) = (o.a, o.b, o.pos);
    let (aa, ab) = (AddressRegister(a), AddressRegister(b));
    let absolute = o.imm as u32;
    let target = pc.wrapping_add(absolute);
    match op {
        Op::J => format!("j 0x{target:x}"),
        Op::Ja => format!("ja 0x{absolute:x}"),
        Op::Ji => format!("ji {aa}"),
        Op::Jl => format!("jl 0x{target:x}"),
        Op::Jla => format!("jla 0x{absolute:x}"),
        Op::Jli => format!("jli {aa}"),
        Op::Jump(c) => format!("{} %d{a},%d{b},0x{target:x}", condition(c)),
        Op::JumpConst(c) => {
            let k = if c.unsigned() {
                i32::from(b)
            } else {
                sext(b.into(), 4)
            };
            format!("{} %d{a},{k},0x{target:x}", condition(c))
        }
        Op::JzD => format!("jz %d{a},0x{target:x}"),
        Op::JnzD => format!("jnz %d{a},0x{target:x}"),
        Op::Jgez => format!("jgez %d{a},0x{target:x}"),
        Op::Jgtz => format!("jgtz %d{a},0x{target:x}"),
        Op::Jlez => format!("jlez %d{a},0x{target:x}"),
        Op::Jltz => format!("jltz %d{a},0x{target:x}"),
        Op::JzT => format!("jz.t %d{a},{pos},0x{target:x}"),
        Op::JnzT => format!("jnz.t %d{a},{pos},0x{target:x}"),
        Op::JeqA => format!("jeq.a {aa},{ab},0x{target:x}"),
        Op::JneA => format!("jne.a {aa},{ab},0x{target:x}"),
        Op::JzA => format!("jz.a {aa},0x{target:x}"),
        Op::JnzA => format!("jnz.a {aa},0x{target:x}"),
        Op::Loop => format!("loop {aa},0x{target:x}"),
        Op::Loopu => format!("loopu 0x{target:x}"),
        Op::Call => format!("call 0x{target:x}"),
        Op::Calla => format!("calla 0x{absolute:x}"),
        Op::Calli => format!("calli {aa}"),
        Op::Fcall => format!("fcall 0x{target:x}"),
        Op::Fcalla => format!("fcalla 0x{absolute:x}"),
        Op::Fcalli => format!("fcalli {aa}"),
        Op::Ret => "ret".into(),
        Op::Fret => "fret".into(),
        Op::Rfe => "rfe".into(),
        Op::Rfm => "rfm".into(),
        Op::Bisr => format!("bisr {}", o.imm),
        Op::Svlcx => "svlcx".into(),
        Op::Rslcx => "rslcx".into(),
        Op::Syscall => format!("syscall {}", o.imm),
        Op::Trapv => "trapv".into(),
        Op::Trapsv => "trapsv".into(),
        Op::Debug => "debug".into(),
        Op::Nop => "nop".into(),
        Op::Isync => "isync".into(),
        Op::Dsync => "dsync".into(),
        Op::Enable => "enable".into(),
        Op::Disable => "disable".into(),
        Op::DisableD => format!("disable %d{a}"),
        Op::Restore => format!("restore %d{a}"),
        Op::Mfcr => format!("mfcr %d{},{}", o.c, special(o.imm)),
        Op::Mtcr => format!("mtcr {},%d{a}", special(o.imm)),
        Op::Wait => "wait".into(),
        Op::Rstv => "rstv".into(),
    }
}
