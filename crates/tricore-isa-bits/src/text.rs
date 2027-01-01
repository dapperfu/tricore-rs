use crate::op::*;
use tricore_base::Operands;

/// Assembler text, as `objdump` prints it. CRC32B.W has its older name `crc32` there.
pub fn disassemble(op: Op, o: &Operands, _pc: u32) -> String {
    let Operands {
        a,
        b,
        c,
        d,
        n,
        pos,
        imm,
        ..
    } = o;
    match op {
        Op::Shift(shift, count) => {
            let name = match shift {
                Shift::Logical => "sh",
                Shift::Arithmetic => "sha",
                Shift::Saturating => "shas",
                Shift::LogicalHalves => "sh.h",
                Shift::ArithmeticHalves => "sha.h",
            };
            match count {
                Count::Reg => format!("{name} %d{c},%d{a},%d{b}"),
                Count::Const => format!("{name} %d{c},%d{a},{imm}"),
                Count::Short => format!("{name} %d{a},{imm}"),
            }
        }
        Op::Shuffle => format!("shuffle %d{c},%d{a},{imm}"),
        Op::Extract { signed, field } => {
            let name = if signed { "extr" } else { "extr.u" };
            format!("{name} %d{c},%d{a},{}", field_text(field, o))
        }
        Op::Insert(value, field) => format!(
            "insert %d{c},%d{a},{},{}",
            value_text(value, o),
            field_text(field, o)
        ),
        Op::Imask(value, field) => format!(
            "imask %e{c},{},{}",
            value_text(value, o),
            field_text(field, o)
        ),
        Op::ExtractDouble(Field::Const) => format!("dextr %d{c},%d{a},%d{b},{pos}"),
        Op::ExtractDouble(_) => format!("dextr %d{c},%d{a},%d{b},%d{d}"),
        Op::Bit(combine, gate) => {
            let prefix = match combine {
                Combine::Set => "",
                Combine::And => "and.",
                Combine::Or => "or.",
                Combine::Shift => "sh.",
            };
            let gate = match gate {
                Gate::And => "and",
                Gate::Or => "or",
                Gate::Nor => "nor",
                Gate::AndNot => "andn",
                Gate::Nand => "nand",
                Gate::OrNot => "orn",
                Gate::Xnor => "xnor",
                Gate::Xor => "xor",
            };
            format!("{prefix}{gate}.t %d{c},%d{a},{pos},%d{b},{n}")
        }
        Op::InsertBit { invert } => {
            let name = if invert { "insn.t" } else { "ins.t" };
            format!("{name} %d{c},%d{a},{pos},%d{b},{n}")
        }
        Op::Unary(unary) => match unary {
            Unary::LeadingZeros => format!("clz %d{c},%d{a}"),
            Unary::LeadingOnes => format!("clo %d{c},%d{a}"),
            Unary::LeadingSigns => format!("cls %d{c},%d{a}"),
            Unary::LeadingZerosHalves => format!("clz.h %d{c},%d{a}"),
            Unary::LeadingOnesHalves => format!("clo.h %d{c},%d{a}"),
            Unary::LeadingSignsHalves => format!("cls.h %d{c},%d{a}"),
            Unary::Parity => format!("parity %d{c},%d{a}"),
            Unary::Popcount => format!("popcnt.w %d{c},%d{a}"),
            Unary::Split => format!("bsplit %e{c},%d{a}"),
            Unary::Unpack => format!("unpack %e{c},%d{a}"),
        },
        Op::Merge => format!("bmerge %d{c},%d{a},%d{b}"),
        Op::Crc32(crc) => {
            let name = match crc {
                Crc::Byte => "crc32.b",
                Crc::WordBig => "crc32",
                Crc::WordLittle => "crc32l.w",
            };
            format!("{name} %d{c},%d{b},%d{a}")
        }
        Op::CrcN => format!("crcn %d{c},%d{d},%d{a},%d{b}"),
        Op::DivInit(kind) => {
            let suffix = match kind {
                DivInit::Word => "",
                DivInit::WordUnsigned => ".u",
                DivInit::Byte => ".b",
                DivInit::ByteUnsigned => ".bu",
                DivInit::Half => ".h",
                DivInit::HalfUnsigned => ".hu",
            };
            format!("dvinit{suffix} %e{c},%d{a},%d{b}")
        }
        Op::DivStep { signed: true } => format!("dvstep %e{c},%e{d},%d{b}"),
        Op::DivStep { signed: false } => format!("dvstep.u %e{c},%e{d},%d{b}"),
        Op::DivAdjust => format!("dvadj %e{c},%e{d},%d{b}"),
        Op::Divide { signed: true } => format!("div %e{c},%d{a},%d{b}"),
        Op::Divide { signed: false } => format!("div.u %e{c},%d{a},%d{b}"),
        Op::Pack => format!("pack %d{c},%e{d},%d{a}"),
    }
}

fn value_text(value: Value, o: &Operands) -> String {
    match value {
        Value::Reg => format!("%d{}", o.b),
        Value::Const => o.imm.to_string(),
    }
}

fn field_text(field: Field, o: &Operands) -> String {
    match field {
        Field::Const => format!("{},{}", o.pos, o.width),
        Field::RegPos => format!("%d{},{}", o.d, o.width),
        Field::Pair => format!("%e{}", o.d),
    }
}
