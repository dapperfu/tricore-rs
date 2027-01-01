use crate::op::{Arith, Combine, Cond, Extreme, Form, Kind, Lane, Logic, Op, Range};
use std::borrow::Cow;
use tricore_base::Operands;

/// Assembler text, as `objdump` prints it.
pub fn disassemble(op: Op, o: &Operands, _pc: u32) -> String {
    let Operands {
        a, b, c, d, imm, ..
    } = *o;
    if op.kind == Kind::Logic(Logic::Nor) && op.form == Form::CAImm && imm == 0 && a == c {
        return format!("not %d{c}");
    }
    let name = mnemonic(op);
    match op.form {
        Form::C => format!("{name} %d{c}"),
        Form::CA => format!("{name} %d{c},%d{a}"),
        Form::CB => format!("{name} %d{c},%d{b}"),
        Form::CAB => format!("{name} %d{c},%d{a},%d{b}"),
        Form::CDB => format!("{name} %d{c},%d{d},%d{b}"),
        Form::CDAB => format!("{name} %d{c},%d{d},%d{a},%d{b}"),
        Form::EcB => format!("{name} %e{c},%d{b}"),
        Form::EcAB => format!("{name} %e{c},%d{a},%d{b}"),
        Form::EcEdB => format!("{name} %e{c},%e{d},%d{b}"),
        Form::CImm | Form::CImmU => format!("{name} %d{c},{imm}"),
        Form::CHigh => format!("{name} %d{c},{}", imm as u32 >> 16),
        Form::CAImm | Form::CAImm16 => format!("{name} %d{c},%d{a},{imm}"),
        Form::CAHigh => format!("{name} %d{c},%d{a},{}", imm as u32 >> 16),
        Form::CDImm => format!("{name} %d{c},%d{d},{imm}"),
        Form::CDAImm => format!("{name} %d{c},%d{d},%d{a},{imm}"),
        Form::EcImm => format!("{name} %e{c},{imm}"),
    }
}

fn mnemonic(op: Op) -> Cow<'static, str> {
    let negated = |when: bool| if when { "" } else { "n" };
    match op.kind {
        Kind::Arith(Arith::Add, ..) if op.form == Form::CAImm16 => "addi".into(),
        Kind::Arith(Arith::Add, ..) if op.form == Form::CAHigh => "addih".into(),
        Kind::Arith(arith, lane, range) => {
            let saturating = if range == Range::Wrap { "" } else { "s" };
            let suffix = suffix(lane, range == Range::Unsigned);
            format!("{}{saturating}{suffix}", arith_name(arith)).into()
        }
        Kind::Carry { subtract, carry_in } => match (subtract, carry_in) {
            (false, false) => "addx",
            (false, true) => "addc",
            (true, false) => "subx",
            (true, true) => "subc",
        }
        .into(),
        Kind::Logic(logic) => match logic {
            Logic::And => "and",
            Logic::Nand => "nand",
            Logic::Or => "or",
            Logic::Nor => "nor",
            Logic::Xor => "xor",
            Logic::Xnor => "xnor",
            Logic::Andn => "andn",
            Logic::Orn => "orn",
        }
        .into(),
        Kind::Compare(combine, cond) => {
            let prefix = match combine {
                Combine::Replace => "",
                Combine::And => "and.",
                Combine::Or => "or.",
                Combine::Xor => "xor.",
                Combine::Shift => "sh.",
            };
            let (name, unsigned) = cond_name(cond);
            format!("{prefix}{name}{}", suffix(Lane::W, unsigned)).into()
        }
        Kind::CompareLanes(cond, lane) => {
            let (name, unsigned) = cond_name(cond);
            let suffix = match (lane, unsigned) {
                (Lane::W, false) => ".w",
                (Lane::W, true) => ".wu",
                _ => suffix(lane, unsigned),
            };
            format!("{name}{suffix}").into()
        }
        Kind::EqAny(lane) => format!("eqany{}", suffix(lane, false)).into(),
        Kind::Extreme(extreme, lane) => {
            let (name, unsigned) = extreme_name(extreme);
            format!("{name}{}", suffix(lane, unsigned)).into()
        }
        Kind::Indexed(extreme) => {
            let (name, unsigned) = extreme_name(extreme);
            format!("ix{name}{}", suffix(Lane::W, unsigned)).into()
        }
        Kind::Conditional { arith, when } => {
            format!("c{}{}", arith_name(arith), negated(when)).into()
        }
        Kind::Select { when } => format!("sel{}", negated(when)).into(),
        Kind::ConditionalMove { when } => format!("cmov{}", negated(when)).into(),
        Kind::Saturate(lane, range) => {
            format!("sat{}", suffix(lane, range == Range::Unsigned)).into()
        }
        Kind::Mov => match op.form {
            Form::CImmU => "mov.u",
            Form::CHigh => "movh",
            _ => "mov",
        }
        .into(),
        Kind::MovExtended | Kind::MovPair => "mov".into(),
    }
}

const fn suffix(lane: Lane, unsigned: bool) -> &'static str {
    match (lane, unsigned) {
        (Lane::B, false) => ".b",
        (Lane::B, true) => ".bu",
        (Lane::H, false) => ".h",
        (Lane::H, true) => ".hu",
        (Lane::W, false) => "",
        (Lane::W, true) => ".u",
    }
}

const fn arith_name(arith: Arith) -> &'static str {
    match arith {
        Arith::Add => "add",
        Arith::Sub => "sub",
        Arith::Rsub => "rsub",
        Arith::AbsDif => "absdif",
        Arith::Abs => "abs",
    }
}

const fn cond_name(cond: Cond) -> (&'static str, bool) {
    match cond {
        Cond::Eq => ("eq", false),
        Cond::Ne => ("ne", false),
        Cond::Lt => ("lt", false),
        Cond::LtU => ("lt", true),
        Cond::Ge => ("ge", false),
        Cond::GeU => ("ge", true),
    }
}

const fn extreme_name(extreme: Extreme) -> (&'static str, bool) {
    match extreme {
        Extreme::Min => ("min", false),
        Extreme::MinU => ("min", true),
        Extreme::Max => ("max", false),
        Extreme::MaxU => ("max", true),
    }
}
