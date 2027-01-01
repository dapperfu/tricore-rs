use crate::op::{Arith, Combine, Cond, Extreme, Form, Kind, Lane, Logic, Op, Range};
use tricore_base::{Operands, sext};

/// Data register that the 16-bit formats use implicitly.
const D15: u8 = 15;

/// Decodes an instruction of this group. A 16-bit instruction is in the low half of `word`.
/// `None` means that the word belongs to another group or to none.
///
/// Reserved fields must be zero, as binutils 2.40 `objdump` requires. An odd register for a pair
/// decodes, because that is an operand trap and not an illegal opcode.
pub fn decode(word: u32) -> Option<(Op, Operands)> {
    let (kind, form, operands) = if word & 1 == 0 {
        decode16(word)?
    } else {
        decode32(word)?
    };
    Some((Op { kind, form }, operands))
}

type Decoded = (Kind, Form, Operands);

const ADD: Kind = Kind::Arith(Arith::Add, Lane::W, Range::Wrap);
const SUB: Kind = Kind::Arith(Arith::Sub, Lane::W, Range::Wrap);

const fn field(word: u32, low: u32, bits: u32) -> u32 {
    word >> low & ((1 << bits) - 1)
}

/// A 4-bit register field.
const fn reg(word: u32, low: u32) -> u8 {
    field(word, low, 4) as u8
}

fn decode16(word: u32) -> Option<Decoded> {
    let (s1, s2) = (reg(word, 8), reg(word, 12));
    let const4 = sext(field(word, 12, 4), 4);
    let const8 = field(word, 8, 8) as i32;
    // The destination is also the first source.
    let update_b = Operands {
        a: s1,
        b: s2,
        c: s1,
        d: D15,
        ..Operands::default()
    };
    let update_imm = Operands {
        a: s1,
        c: s1,
        d: D15,
        imm: const4,
        ..Operands::default()
    };
    let d15_imm8 = Operands {
        a: D15,
        c: D15,
        imm: const8,
        ..Operands::default()
    };
    let from_d15 = |o: Operands| Operands { a: D15, ..o };
    let to_d15 = |o: Operands| Operands { c: D15, ..o };
    let compare = |cond| Kind::Compare(Combine::Replace, cond);
    let saturating = |arith| Kind::Arith(arith, Lane::W, Range::Signed);

    Some(match word & 0xFF {
        0x02 => (Kind::Mov, Form::CB, update_b),
        0x82 => (Kind::Mov, Form::CImm, update_imm),
        0xD2 => (Kind::MovExtended, Form::EcImm, update_imm),
        0xDA => (Kind::Mov, Form::CImm, d15_imm8),
        0x12 => (ADD, Form::CAB, from_d15(update_b)),
        0x1A => (ADD, Form::CAB, to_d15(update_b)),
        0x42 => (ADD, Form::CB, update_b),
        0x92 => (ADD, Form::CAImm, from_d15(update_imm)),
        0x9A => (ADD, Form::CAImm, to_d15(update_imm)),
        0xC2 => (ADD, Form::CImm, update_imm),
        0x52 => (SUB, Form::CAB, from_d15(update_b)),
        0x5A => (SUB, Form::CAB, to_d15(update_b)),
        0xA2 => (SUB, Form::CB, update_b),
        0x22 => (saturating(Arith::Add), Form::CB, update_b),
        0x62 => (saturating(Arith::Sub), Form::CB, update_b),
        0x16 => (Kind::Logic(Logic::And), Form::CImm, d15_imm8),
        0x96 => (Kind::Logic(Logic::Or), Form::CImm, d15_imm8),
        0x26 => (Kind::Logic(Logic::And), Form::CB, update_b),
        0xA6 => (Kind::Logic(Logic::Or), Form::CB, update_b),
        0xC6 => (Kind::Logic(Logic::Xor), Form::CB, update_b),
        0x2A => (Kind::ConditionalMove { when: true }, Form::CDB, update_b),
        0x6A => (Kind::ConditionalMove { when: false }, Form::CDB, update_b),
        0xAA => (
            Kind::ConditionalMove { when: true },
            Form::CDImm,
            update_imm,
        ),
        0xEA => (
            Kind::ConditionalMove { when: false },
            Form::CDImm,
            update_imm,
        ),
        0x8A => (conditional(Arith::Add, true), Form::CDImm, update_imm),
        0xCA => (conditional(Arith::Add, false), Form::CDImm, update_imm),
        0x3A => (compare(Cond::Eq), Form::CAB, to_d15(update_b)),
        0x7A => (compare(Cond::Lt), Form::CAB, to_d15(update_b)),
        0xBA => (compare(Cond::Eq), Form::CAImm, to_d15(update_imm)),
        0xFA => (compare(Cond::Lt), Form::CAImm, to_d15(update_imm)),
        0x32 | 0x46 => {
            let (kind, form) = match (word & 0xFF, s2) {
                (0x32, 0) => (Kind::Saturate(Lane::B, Range::Signed), Form::C),
                (0x32, 1) => (Kind::Saturate(Lane::B, Range::Unsigned), Form::C),
                (0x32, 2) => (Kind::Saturate(Lane::H, Range::Signed), Form::C),
                (0x32, 3) => (Kind::Saturate(Lane::H, Range::Unsigned), Form::C),
                (0x32, 5) => (Kind::Arith(Arith::Rsub, Lane::W, Range::Wrap), Form::C),
                // NOT is NOR with zero, in both lengths.
                (0x46, 0) => (Kind::Logic(Logic::Nor), Form::CAImm),
                _ => return None,
            };
            let o = Operands {
                a: s1,
                c: s1,
                ..Operands::default()
            };
            (kind, form, o)
        }
        _ => return None,
    })
}

fn decode32(word: u32) -> Option<Decoded> {
    let registers = Operands {
        a: reg(word, 8),
        b: reg(word, 12),
        c: reg(word, 28),
        d: reg(word, 24),
        ..Operands::default()
    };
    match word & 0xFF {
        0x0B => {
            let (kind, form) = register_arithmetic(field(word, 20, 8))?;
            let reserved = match form {
                Form::CB | Form::EcB => 0x000F_0F00,
                Form::CA => 0x000F_F000,
                _ => 0x000F_0000,
            };
            (word & reserved == 0).then_some((kind, form, without_d(registers)))
        }
        0x0F if field(word, 16, 4) == 0 => {
            let logic = logic(field(word, 20, 8))?;
            Some((Kind::Logic(logic), Form::CAB, without_d(registers)))
        }
        0x8B => {
            let op2 = field(word, 21, 7);
            let kind = constant_arithmetic(op2)?;
            let imm = match kind {
                Kind::Compare(_, Cond::LtU | Cond::GeU)
                | Kind::Extreme(Extreme::MinU | Extreme::MaxU, _) => field(word, 12, 9) as i32,
                _ => sext(field(word, 12, 9), 9),
            };
            Some((kind, Form::CAImm, constant(registers, imm)))
        }
        0x8F => {
            let logic = logic(field(word, 21, 7))?;
            let imm = field(word, 12, 9) as i32;
            Some((Kind::Logic(logic), Form::CAImm, constant(registers, imm)))
        }
        0x2B if field(word, 16, 4) == 0 => Some((
            conditional_group(field(word, 20, 4))?,
            Form::CDAB,
            registers,
        )),
        0xAB => {
            let op2 = field(word, 21, 3);
            // CSUB and CSUBN have no form with a constant.
            if matches!(op2, 2 | 3) {
                return None;
            }
            let o = Operands {
                b: 0,
                imm: sext(field(word, 12, 9), 9),
                ..registers
            };
            Some((conditional_group(op2)?, Form::CDAImm, o))
        }
        0x6B if word & 0x000F_0F00 == 0 => {
            let extreme = extreme(field(word, 20, 4).checked_sub(8)?)?;
            Some((Kind::Indexed(extreme), Form::EcEdB, registers))
        }
        0x1B | 0x3B | 0x7B | 0x9B | 0xBB | 0xFB => constant16(word, registers),
        _ => None,
    }
}

const fn without_d(o: Operands) -> Operands {
    Operands { d: 0, ..o }
}

const fn constant(o: Operands, imm: i32) -> Operands {
    Operands {
        b: 0,
        d: 0,
        imm,
        ..o
    }
}

fn constant16(word: u32, registers: Operands) -> Option<Decoded> {
    let value = field(word, 12, 16);
    let (signed, unsigned, high) = (sext(value, 16), value as i32, (value << 16) as i32);
    let (kind, form, imm) = match word & 0xFF {
        0x1B => (ADD, Form::CAImm16, signed),
        0x9B => (ADD, Form::CAHigh, high),
        // The other instructions have no first source.
        _ if registers.a != 0 => return None,
        0x3B => (Kind::Mov, Form::CImm, signed),
        0xBB => (Kind::Mov, Form::CImmU, unsigned),
        0x7B => (Kind::Mov, Form::CHigh, high),
        0xFB => (Kind::MovExtended, Form::EcImm, signed),
        _ => return None,
    };
    Some((kind, form, constant(registers, imm)))
}

const fn conditional(arith: Arith, when: bool) -> Kind {
    Kind::Conditional { arith, when }
}

fn conditional_group(op2: u32) -> Option<Kind> {
    Some(match op2 {
        0 => conditional(Arith::Add, true),
        1 => conditional(Arith::Add, false),
        2 => conditional(Arith::Sub, true),
        3 => conditional(Arith::Sub, false),
        4 => Kind::Select { when: true },
        5 => Kind::Select { when: false },
        _ => return None,
    })
}

/// Both formats number the bitwise operations alike.
fn logic(op2: u32) -> Option<Logic> {
    Some(match op2 {
        0x08 => Logic::And,
        0x09 => Logic::Nand,
        0x0A => Logic::Or,
        0x0B => Logic::Nor,
        0x0C => Logic::Xor,
        0x0D => Logic::Xnor,
        0x0E => Logic::Andn,
        0x0F => Logic::Orn,
        _ => return None,
    })
}

/// The order that all groups of word comparisons share.
fn cond(index: u32) -> Option<Cond> {
    Some(match index {
        0 => Cond::Eq,
        1 => Cond::Ne,
        2 => Cond::Lt,
        3 => Cond::LtU,
        4 => Cond::Ge,
        5 => Cond::GeU,
        _ => return None,
    })
}

fn extreme(index: u32) -> Option<Extreme> {
    Some(match index {
        0 => Extreme::Min,
        1 => Extreme::MinU,
        2 => Extreme::Max,
        3 => Extreme::MaxU,
        _ => return None,
    })
}

/// Secondary opcodes with the same meaning for a register and for a constant.
fn common_arithmetic(op2: u32) -> Option<Kind> {
    use Arith::{AbsDif, Add};
    use Range::{Signed, Unsigned, Wrap};
    Some(match op2 {
        0x00 => ADD,
        0x02 => Kind::Arith(Add, Lane::W, Signed),
        0x03 => Kind::Arith(Add, Lane::W, Unsigned),
        0x04 | 0x05 => Kind::Carry {
            subtract: false,
            carry_in: op2 == 0x05,
        },
        0x0E => Kind::Arith(AbsDif, Lane::W, Wrap),
        0x0F => Kind::Arith(AbsDif, Lane::W, Signed),
        0x10..=0x15 => Kind::Compare(Combine::Replace, cond(op2 - 0x10)?),
        0x18..=0x1B => Kind::Extreme(extreme(op2 - 0x18)?, Lane::W),
        0x20..=0x25 => Kind::Compare(Combine::And, cond(op2 - 0x20)?),
        0x27..=0x2C => Kind::Compare(Combine::Or, cond(op2 - 0x27)?),
        0x2F..=0x34 => Kind::Compare(Combine::Xor, cond(op2 - 0x2F)?),
        0x37..=0x3C => Kind::Compare(Combine::Shift, cond(op2 - 0x37)?),
        0x56 => Kind::EqAny(Lane::B),
        0x76 => Kind::EqAny(Lane::H),
        _ => return None,
    })
}

fn constant_arithmetic(op2: u32) -> Option<Kind> {
    Some(match op2 {
        0x08 => Kind::Arith(Arith::Rsub, Lane::W, Range::Wrap),
        0x0A => Kind::Arith(Arith::Rsub, Lane::W, Range::Signed),
        0x0B => Kind::Arith(Arith::Rsub, Lane::W, Range::Unsigned),
        _ => common_arithmetic(op2)?,
    })
}

fn register_arithmetic(op2: u32) -> Option<(Kind, Form)> {
    use Arith::{Abs, AbsDif, Add, Sub};
    use Lane::{B, H, W};
    use Range::{Signed, Unsigned, Wrap};
    let kind = match op2 {
        0x08 => SUB,
        0x0A => Kind::Arith(Sub, W, Signed),
        0x0B => Kind::Arith(Sub, W, Unsigned),
        0x0C | 0x0D => Kind::Carry {
            subtract: true,
            carry_in: op2 == 0x0D,
        },
        0x1C => return Some((Kind::Arith(Abs, W, Wrap), Form::CB)),
        0x1D => return Some((Kind::Arith(Abs, W, Signed), Form::CB)),
        0x1F => return Some((Kind::Mov, Form::CB)),
        0x40 => Kind::Arith(Add, B, Wrap),
        0x48 => Kind::Arith(Sub, B, Wrap),
        0x4E => Kind::Arith(AbsDif, B, Wrap),
        0x50 => Kind::CompareLanes(Cond::Eq, B),
        0x52 => Kind::CompareLanes(Cond::Lt, B),
        0x53 => Kind::CompareLanes(Cond::LtU, B),
        0x58..=0x5B => Kind::Extreme(extreme(op2 - 0x58)?, B),
        0x5C => return Some((Kind::Arith(Abs, B, Wrap), Form::CB)),
        0x5E => return Some((Kind::Saturate(B, Signed), Form::CA)),
        0x5F => return Some((Kind::Saturate(B, Unsigned), Form::CA)),
        0x60 => Kind::Arith(Add, H, Wrap),
        0x62 => Kind::Arith(Add, H, Signed),
        0x63 => Kind::Arith(Add, H, Unsigned),
        0x68 => Kind::Arith(Sub, H, Wrap),
        0x6A => Kind::Arith(Sub, H, Signed),
        0x6B => Kind::Arith(Sub, H, Unsigned),
        0x6E => Kind::Arith(AbsDif, H, Wrap),
        0x6F => Kind::Arith(AbsDif, H, Signed),
        0x70 => Kind::CompareLanes(Cond::Eq, H),
        0x72 => Kind::CompareLanes(Cond::Lt, H),
        0x73 => Kind::CompareLanes(Cond::LtU, H),
        0x78..=0x7B => Kind::Extreme(extreme(op2 - 0x78)?, H),
        0x7C => return Some((Kind::Arith(Abs, H, Wrap), Form::CB)),
        0x7D => return Some((Kind::Arith(Abs, H, Signed), Form::CB)),
        0x7E => return Some((Kind::Saturate(H, Signed), Form::CA)),
        0x7F => return Some((Kind::Saturate(H, Unsigned), Form::CA)),
        0x80 => return Some((Kind::MovExtended, Form::EcB)),
        0x81 => return Some((Kind::MovPair, Form::EcAB)),
        0x90 => Kind::CompareLanes(Cond::Eq, W),
        0x92 => Kind::CompareLanes(Cond::Lt, W),
        0x93 => Kind::CompareLanes(Cond::LtU, W),
        _ => common_arithmetic(op2)?,
    };
    Some((kind, Form::CAB))
}
