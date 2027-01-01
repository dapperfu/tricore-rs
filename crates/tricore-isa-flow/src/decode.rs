//! Decoder. Reserved fields must be zero, as the GNU assembler for TC1.6.2 writes them.
use crate::{Cond, Op};
use tricore_base::{Operands, sext};

const fn reg(word: u32, shift: u32) -> u8 {
    (word >> shift & 0xF) as u8
}

const fn disp15(word: u32) -> i32 {
    sext(word >> 16, 15) * 2
}

const fn disp24(word: u32) -> u32 {
    word >> 16 | (word >> 8 & 0xFF) << 16
}

fn relative24(op: Op, word: u32) -> Option<(Op, Operands)> {
    let imm = sext(disp24(word), 24) * 2;
    Some((
        op,
        Operands {
            imm,
            ..Default::default()
        },
    ))
}

/// The top four bits of the displacement are the segment, the others the offset in it.
fn absolute24(op: Op, word: u32) -> Option<(Op, Operands)> {
    let d = disp24(word);
    let imm = ((d >> 20) << 28 | (d & 0xF_FFFF) << 1) as i32;
    Some((
        op,
        Operands {
            imm,
            ..Default::default()
        },
    ))
}

/// BRC and BRR: registers or a constant in the bits 8 and 12, condition in bit 31.
fn compare(ops: [Op; 2], word: u32) -> Option<(Op, Operands)> {
    let [clear, set] = ops;
    let op = if word >> 31 == 0 { clear } else { set };
    let (a, b, imm) = (reg(word, 8), reg(word, 12), disp15(word));
    Some((
        op,
        Operands {
            a,
            b,
            imm,
            ..Default::default()
        },
    ))
}

/// BRN: the bit number has its top bit in bit 7.
fn test_bit(word: u32) -> Option<(Op, Operands)> {
    let op = if word >> 31 == 0 { Op::JzT } else { Op::JnzT };
    let pos = reg(word, 12) + 16 * (word >> 7 & 1) as u8;
    let (a, imm) = (reg(word, 8), disp15(word));
    Some((
        op,
        Operands {
            a,
            pos,
            imm,
            ..Default::default()
        },
    ))
}

fn register(op: Op, a: u8) -> Option<(Op, Operands)> {
    Some((
        op,
        Operands {
            a,
            ..Default::default()
        },
    ))
}

fn plain(op: Op) -> Option<(Op, Operands)> {
    Some((op, Operands::default()))
}

/// SYS format. Only three operations have a register.
fn system(word: u32) -> Option<(Op, Operands)> {
    let a = reg(word, 8);
    match word & !0xF00 {
        0x03C0_000D => return register(Op::DisableD, a),
        0x0380_000D => return register(Op::Restore, a),
        _ => {}
    }
    plain(match word {
        0x0000_000D => Op::Nop,
        0x00C0_000D => Op::Fret,
        0x0100_000D => Op::Debug,
        0x0140_000D => Op::Rfm,
        0x0180_000D => Op::Ret,
        0x01C0_000D => Op::Rfe,
        0x0200_000D => Op::Svlcx,
        0x0240_000D => Op::Rslcx,
        0x0300_000D => Op::Enable,
        0x0340_000D => Op::Disable,
        0x0480_000D => Op::Dsync,
        0x04C0_000D => Op::Isync,
        0x0500_000D => Op::Trapv,
        0x0540_000D => Op::Trapsv,
        0x0580_000D => Op::Wait,
        _ => return None,
    })
}

fn indirect(word: u32) -> Option<(Op, Operands)> {
    let op = match word & 0xFFFF_F0FF {
        0x0000_002D => Op::Calli,
        0x0010_002D => Op::Fcalli,
        0x0020_002D => Op::Jli,
        0x0030_002D => Op::Ji,
        _ => return None,
    };
    register(op, reg(word, 8))
}

fn constant(word: u32) -> Option<(Op, Operands)> {
    let op = match word & 0xFFE0_0FFF {
        0x0000_00AD => Op::Bisr,
        0x0080_00AD => Op::Syscall,
        _ => return None,
    };
    let imm = (word >> 12 & 0x1FF) as i32;
    Some((
        op,
        Operands {
            imm,
            ..Default::default()
        },
    ))
}

fn special_register(word: u32) -> Option<(Op, Operands)> {
    let (imm, a, c) = ((word >> 12 & 0xFFFF) as i32, reg(word, 8), reg(word, 28));
    match (word & 0xFF, a, c) {
        (0x4D, 0, _) => Some((
            Op::Mfcr,
            Operands {
                c,
                imm,
                ..Default::default()
            },
        )),
        (0xCD, _, 0) => Some((
            Op::Mtcr,
            Operands {
                a,
                imm,
                ..Default::default()
            },
        )),
        _ => None,
    }
}

/// A 16-bit branch has a displacement of four bits that is extended with zeros, or with ones
/// for LOOP. `far` adds 16 halfwords.
fn short(op: Op, a: u8, word: u32, far: bool) -> Option<(Op, Operands)> {
    let imm = (word >> 8 & 0xF) as i32 * 2 + if far { 32 } else { 0 };
    let b = reg(word, 12);
    let o = match op {
        Op::Jump(_) | Op::JumpConst(_) => Operands {
            a,
            b,
            imm,
            ..Default::default()
        },
        Op::JzT | Op::JnzT => Operands {
            a,
            pos: b,
            imm,
            ..Default::default()
        },
        _ => Operands {
            a: b,
            imm,
            ..Default::default()
        },
    };
    Some((op, o))
}

fn short_wide(op: Op, word: u32) -> Option<(Op, Operands)> {
    let imm = sext(word >> 8 & 0xFF, 8) * 2;
    let a = if op == Op::J || op == Op::Call { 0 } else { 15 };
    Some((
        op,
        Operands {
            a,
            imm,
            ..Default::default()
        },
    ))
}

pub(crate) fn decode(word: u32) -> Option<(Op, Operands)> {
    use Cond::*;
    match word & 0xFF {
        0x1D => relative24(Op::J, word),
        0x5D => relative24(Op::Jl, word),
        0x6D => relative24(Op::Call, word),
        0x61 => relative24(Op::Fcall, word),
        0x9D => absolute24(Op::Ja, word),
        0xDD => absolute24(Op::Jla, word),
        0xED => absolute24(Op::Calla, word),
        0xE1 => absolute24(Op::Fcalla, word),
        0x2D => indirect(word),
        0x5F => compare([Op::Jump(Eq), Op::Jump(Ne)], word),
        0xDF => compare([Op::JumpConst(Eq), Op::JumpConst(Ne)], word),
        0x7F => compare([Op::Jump(Ge), Op::Jump(GeU)], word),
        0xFF => compare([Op::JumpConst(Ge), Op::JumpConst(GeU)], word),
        0x3F => compare([Op::Jump(Lt), Op::Jump(LtU)], word),
        0xBF => compare([Op::JumpConst(Lt), Op::JumpConst(LtU)], word),
        0x1F => compare([Op::Jump(NeInc), Op::Jump(NeDec)], word),
        0x9F => compare([Op::JumpConst(NeInc), Op::JumpConst(NeDec)], word),
        0x7D => compare([Op::JeqA, Op::JneA], word),
        0xBD if word >> 12 & 0xF == 0 => compare([Op::JzA, Op::JnzA], word),
        0x6F | 0xEF => test_bit(word),
        // The counter of LOOP is in the field of the second register.
        0xFD => match (word >> 31, reg(word, 8), reg(word, 12)) {
            (0, 0, a) => Some((
                Op::Loop,
                Operands {
                    a,
                    imm: disp15(word),
                    ..Default::default()
                },
            )),
            (1, 0, 0) => Some((
                Op::Loopu,
                Operands {
                    imm: disp15(word),
                    ..Default::default()
                },
            )),
            _ => None,
        },
        0x0D => system(word),
        0xAD => constant(word),
        0x4D | 0xCD => special_register(word),
        0x2F if word == 0x2F => plain(Op::Rstv),

        0x3C => short_wide(Op::J, word),
        0x5C => short_wide(Op::Call, word),
        0x6E => short_wide(Op::JzD, word),
        0xEE => short_wide(Op::JnzD, word),
        0x1E => short(Op::JumpConst(Eq), 15, word, false),
        0x9E => short(Op::JumpConst(Eq), 15, word, true),
        0x5E => short(Op::JumpConst(Ne), 15, word, false),
        0xDE => short(Op::JumpConst(Ne), 15, word, true),
        0x3E => short(Op::Jump(Eq), 15, word, false),
        0xBE => short(Op::Jump(Eq), 15, word, true),
        0x7E => short(Op::Jump(Ne), 15, word, false),
        0xFE => short(Op::Jump(Ne), 15, word, true),
        0x76 => short(Op::JzD, 0, word, false),
        0xF6 => short(Op::JnzD, 0, word, false),
        0xCE => short(Op::Jgez, 0, word, false),
        0x4E => short(Op::Jgtz, 0, word, false),
        0x8E => short(Op::Jlez, 0, word, false),
        0x0E => short(Op::Jltz, 0, word, false),
        0x2E => short(Op::JzT, 15, word, false),
        0xAE => short(Op::JnzT, 15, word, false),
        0xBC => short(Op::JzA, 0, word, false),
        0x7C => short(Op::JnzA, 0, word, false),
        0xFC => short(Op::Loop, 0, word, false).map(|(op, o)| {
            (
                op,
                Operands {
                    imm: o.imm - 32,
                    ..o
                },
            )
        }),
        0xDC if word >> 12 & 0xF == 0 => register(Op::Ji, reg(word, 8)),
        0xE0 => {
            let imm = (word >> 8 & 0xFF) as i32;
            Some((
                Op::Bisr,
                Operands {
                    imm,
                    ..Default::default()
                },
            ))
        }
        0x00 => match word >> 8 & 0xFF {
            0x00 => plain(Op::Nop),
            0x70 => plain(Op::Fret),
            0x80 => plain(Op::Rfe),
            0x90 => plain(Op::Ret),
            0xA0 => plain(Op::Debug),
            _ => None,
        },
        _ => None,
    }
}
