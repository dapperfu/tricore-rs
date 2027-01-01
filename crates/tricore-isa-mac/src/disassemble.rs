use crate::op::{Acc, Form, Halves, Op, Part, Source};
use tricore_base::Operands;

/// Assembler text, as `objdump` prints it. No operation of this group uses `pc`.
pub fn disassemble(op: Op, o: &Operands, _pc: u32) -> String {
    let register = |wide: bool, n: u8| format!("%{}{n}", if wide { 'e' } else { 'd' });
    let mut operands = vec![register(op.wide_result(), o.c)];
    if op.acc() != Acc::Load {
        operands.push(register(op.wide_accumulator(), o.d));
    }
    let a = register(false, o.a);
    let b = register(false, o.b);
    match op {
        Op::Integer { source, .. } => match source {
            Source::Register => operands.extend([a, b]),
            Source::Immediate => operands.extend([a, o.imm.to_string()]),
            Source::Short => operands.push(b),
        },
        Op::Fraction { parts, .. } => operands.extend([
            a + part_suffix(parts.0),
            b + part_suffix(parts.1),
            o.n.to_string(),
        ]),
        Op::Packed { halves, .. } => {
            operands.extend([a, b + halves_suffix(halves), o.n.to_string()]);
        }
    }
    format!("{} {}", mnemonic(op), operands.join(","))
}

fn mnemonic(op: Op) -> String {
    let base = match op.acc() {
        Acc::Load => "mul",
        Acc::Add => "madd",
        Acc::Sub => "msub",
        Acc::AddSub => "maddsu",
        Acc::SubAdd => "msubad",
    };
    let (stage, saturate, suffix) = match op {
        Op::Integer {
            signed, saturate, ..
        } => ("", saturate, if signed { "" } else { ".u" }),
        Op::Fraction {
            round, saturate, ..
        } => (if round { "r" } else { "" }, saturate, ".q"),
        Op::Packed { form, saturate, .. } => {
            let stage = match form {
                Form::Words => "",
                Form::Merged => "m",
                Form::Rounded | Form::RoundedWide => "r",
            };
            (stage, saturate, ".h")
        }
    };
    format!("{base}{stage}{}{suffix}", if saturate { "s" } else { "" })
}

const fn part_suffix(part: Part) -> &'static str {
    match part {
        Part::Word => "",
        Part::Lower => "l",
        Part::Upper => "u",
    }
}

const fn halves_suffix(halves: Halves) -> &'static str {
    match halves {
        Halves::Ul => "ul",
        Halves::Lu => "lu",
        Halves::Ll => "ll",
        Halves::Uu => "uu",
    }
}
