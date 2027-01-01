//! Instruction words and assembler text of the group.

use serde::{Deserialize, Serialize};
use tricore_base::Operands;

/// Operations of this group. The register fields of [`Operands`] are used as follows:
///
/// - ADD.F, SUB.F: D\[c\] = D\[d\] ± D\[a\]
/// - MADD.F, MSUB.F: D\[c\] = D\[d\] ± D\[a\] * D\[b\]
/// - MUL.F, DIV.F, CMP.F, Q31TOF, FTOQ31, FTOQ31Z: D\[c\] from D\[a\] and D\[b\]
/// - UPDFL: PSW from D\[a\]
/// - all others: D\[c\] from D\[a\]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op {
    AddF,
    SubF,
    MulF,
    DivF,
    MaddF,
    MsubF,
    CmpF,
    Itof,
    Utof,
    Q31tof,
    Ftoi,
    Ftoiz,
    Ftou,
    Ftouz,
    Ftoq31,
    Ftoq31z,
    Ftohp,
    Hptof,
    QseedF,
    Updfl,
}

/// Register fields that an instruction names, in the order of the assembler.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Form {
    Cda,
    Cdab,
    Cab,
    Ca,
    A,
}

struct Encoding {
    op: Op,
    name: &'static str,
    form: Form,
    /// Bits 7:0.
    primary: u8,
    /// Bits 23:20 for the forms with the D\[d\] field, otherwise bits 27:20.
    secondary: u8,
}

const fn row(op: Op, name: &'static str, form: Form, primary: u8, secondary: u8) -> Encoding {
    Encoding {
        op,
        name,
        form,
        primary,
        secondary,
    }
}

/// Purpose: The one table from which decoder and disassembler work.
/// Requirements: None
/// Plans: 71@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: reference/llvm-tricore/lib/Target/TriCore/TriCoreInstrInfo.td, FPU Instructions
const ENCODINGS: [Encoding; 20] = [
    row(Op::AddF, "add.f", Form::Cda, 0x6B, 0x2),
    row(Op::SubF, "sub.f", Form::Cda, 0x6B, 0x3),
    row(Op::MaddF, "madd.f", Form::Cdab, 0x6B, 0x6),
    row(Op::MsubF, "msub.f", Form::Cdab, 0x6B, 0x7),
    row(Op::CmpF, "cmp.f", Form::Cab, 0x4B, 0x00),
    row(Op::MulF, "mul.f", Form::Cab, 0x4B, 0x04),
    row(Op::DivF, "div.f", Form::Cab, 0x4B, 0x05),
    row(Op::Updfl, "updfl", Form::A, 0x4B, 0x0C),
    row(Op::Ftoi, "ftoi", Form::Ca, 0x4B, 0x10),
    row(Op::Ftoq31, "ftoq31", Form::Cab, 0x4B, 0x11),
    row(Op::Ftou, "ftou", Form::Ca, 0x4B, 0x12),
    row(Op::Ftoiz, "ftoiz", Form::Ca, 0x4B, 0x13),
    row(Op::Itof, "itof", Form::Ca, 0x4B, 0x14),
    row(Op::Q31tof, "q31tof", Form::Cab, 0x4B, 0x15),
    row(Op::Utof, "utof", Form::Ca, 0x4B, 0x16),
    row(Op::Ftouz, "ftouz", Form::Ca, 0x4B, 0x17),
    row(Op::Ftoq31z, "ftoq31z", Form::Cab, 0x4B, 0x18),
    row(Op::QseedF, "qseed.f", Form::Ca, 0x4B, 0x19),
    row(Op::Hptof, "hptof", Form::Ca, 0x4B, 0x24),
    row(Op::Ftohp, "ftohp", Form::Ca, 0x4B, 0x25),
];

/// Decodes an instruction of this group. A 16-bit instruction is in the low half of `word`.
/// `None` means that the word belongs to another group or to none.
///
/// A reserved field that is not zero gives `None`, as in `objdump`. The exception is bits 31:28
/// of UPDFL: the assembler repeats D\[a\] there and `objdump` ignores them.
pub fn decode(word: u32) -> Option<(Op, Operands)> {
    let field = |low: u32| (word >> low & 15) as u8;
    // Bits 19:16 hold the constant 1 in the whole group. Others use the same opcodes without it.
    if field(16) != 1 {
        return None;
    }
    let primary = word as u8;
    let encoding = ENCODINGS.iter().find(|e| {
        let secondary = match e.form {
            Form::Cda | Form::Cdab => field(20),
            Form::Cab | Form::Ca | Form::A => (word >> 20) as u8,
        };
        e.primary == primary && e.secondary == secondary
    })?;
    let has_b = matches!(encoding.form, Form::Cdab | Form::Cab);
    if !has_b && field(12) != 0 {
        return None;
    }
    let has_d = matches!(encoding.form, Form::Cda | Form::Cdab);
    let operands = Operands {
        a: field(8),
        b: field(12),
        c: if encoding.form == Form::A {
            0
        } else {
            field(28)
        },
        d: if has_d { field(24) } else { 0 },
        ..Operands::default()
    };
    Some((encoding.op, operands))
}

/// Assembler text, as `objdump` prints it. No operation of the group depends on `pc`.
pub fn disassemble(op: Op, o: &Operands, _pc: u32) -> String {
    let Some(encoding) = ENCODINGS.iter().find(|e| e.op == op) else {
        return String::new();
    };
    let Operands { a, b, c, d, .. } = o;
    let name = encoding.name;
    match encoding.form {
        Form::Cda => format!("{name} %d{c},%d{d},%d{a}"),
        Form::Cdab => format!("{name} %d{c},%d{d},%d{a},%d{b}"),
        Form::Cab => format!("{name} %d{c},%d{a},%d{b}"),
        Form::Ca => format!("{name} %d{c},%d{a}"),
        Form::A => format!("{name} %d{a}"),
    }
}
