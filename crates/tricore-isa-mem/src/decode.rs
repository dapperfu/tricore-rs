use crate::op::{Atomic, Cache, Context, Data, Mode, Op};
use tricore_base::{Operands, sext};

type Decoded = Option<(Op, Operands)>;

const SP: u8 = 10;

const fn nibble(word: u32, at: u32) -> u8 {
    (word >> at & 15) as u8
}

/// Decodes an instruction of this group. A 16-bit instruction is in the low half of `word`.
/// `None` means that the word belongs to another group or to none, or that a field that the
/// format leaves unused is not zero.
pub fn decode(word: u32) -> Decoded {
    if word & 1 == 0 {
        decode16(word)
    } else {
        decode32(word)
    }
}

fn decode16(word: u32) -> Decoded {
    use Data::{A, B, Bu, H, W};
    use Op::{Load, Store};
    let (low, high) = (nibble(word, 8), nibble(word, 12));
    let const8 = (word >> 8 & 0xFF) as i32;
    let memory = |op, a, b, imm| {
        let o = Operands {
            a,
            b,
            imm,
            ..Default::default()
        };
        Some((op, o))
    };
    let register = |op| memory(op, low, high, 0);
    let step = |op, size| memory(op, low, high, size);
    let base_a15 = |op, size| memory(op, low, 15, i32::from(high) * size);
    let data_15 = |op, size| memory(op, 15, high, i32::from(low) * size);
    let stack = |op| memory(op, 15, SP, const8 * 4);
    let arithmetic = |op, a, c, imm| {
        let o = Operands {
            a,
            b: high,
            c,
            imm,
            ..Default::default()
        };
        Some((op, o))
    };
    match word & 0xFF {
        0x04 => step(Load(Bu, Mode::PostStep), 1),
        0x08 => base_a15(Load(Bu, Mode::Base), 1),
        0x0C => data_15(Load(Bu, Mode::Base), 1),
        0x14 => register(Load(Bu, Mode::Register)),
        0x44 => step(Load(W, Mode::PostStep), 4),
        0x48 => base_a15(Load(W, Mode::Base), 4),
        0x4C => data_15(Load(W, Mode::Base), 4),
        0x54 => register(Load(W, Mode::Register)),
        0x58 => stack(Load(W, Mode::Base)),
        0x84 => step(Load(H, Mode::PostStep), 2),
        0x88 => base_a15(Load(H, Mode::Base), 2),
        0x8C => data_15(Load(H, Mode::Base), 2),
        0x94 => register(Load(H, Mode::Register)),
        0xC4 => step(Load(A, Mode::PostStep), 4),
        0xC8 => base_a15(Load(A, Mode::Base), 4),
        0xCC => data_15(Load(A, Mode::Base), 4),
        0xD4 => register(Load(A, Mode::Register)),
        0xD8 => stack(Load(A, Mode::Base)),
        0x24 => step(Store(B, Mode::PostStep), 1),
        0x28 => base_a15(Store(B, Mode::Base), 1),
        0x2C => data_15(Store(B, Mode::Base), 1),
        0x34 => register(Store(B, Mode::Register)),
        0x64 => step(Store(W, Mode::PostStep), 4),
        0x68 => base_a15(Store(W, Mode::Base), 4),
        0x6C => data_15(Store(W, Mode::Base), 4),
        0x74 => register(Store(W, Mode::Register)),
        0x78 => stack(Store(W, Mode::Base)),
        0xA4 => step(Store(H, Mode::PostStep), 2),
        0xA8 => base_a15(Store(H, Mode::Base), 2),
        0xAC => data_15(Store(H, Mode::Base), 2),
        0xB4 => register(Store(H, Mode::Register)),
        0xE4 => step(Store(A, Mode::PostStep), 4),
        0xE8 => base_a15(Store(A, Mode::Base), 4),
        0xEC => data_15(Store(A, Mode::Base), 4),
        0xF4 => register(Store(A, Mode::Register)),
        0xF8 => stack(Store(A, Mode::Base)),
        0x10 | 0x50 | 0x90 | 0xD0 => {
            let (op, mut o) = arithmetic(Op::AddscA, 15, low, 0)?;
            o.n = (word >> 6 & 3) as u8;
            Some((op, o))
        }
        0x20 => {
            let (op, mut o) = arithmetic(Op::SubSp, SP, SP, const8)?;
            o.b = 0;
            Some((op, o))
        }
        0x30 => arithmetic(Op::AddATwo, low, low, 0),
        0x40 => arithmetic(Op::MovAa, 0, low, 0),
        0x60 => arithmetic(Op::MovA, 0, low, 0),
        0x80 => arithmetic(Op::MovD, 0, low, 0),
        0xA0 => arithmetic(Op::MovAConst, 0, low, i32::from(high)),
        0xB0 => arithmetic(Op::AddAConst, low, low, sext(u32::from(high), 4)),
        _ => None,
    }
}

fn decode32(word: u32) -> Decoded {
    use Data::{A, B, Bu, D, Da, H, Hu, Q, W};
    use Op::{Load, Store};
    const ABS: Mode = Mode::Absolute;
    match word & 0xFF {
        0x01 => address_register(word),
        0x05 => absolute(
            word,
            [Load(B, ABS), Load(Bu, ABS), Load(H, ABS), Load(Hu, ABS)].map(Some),
        ),
        0x15 => {
            use Context::{Ldlcx, Lducx, Stlcx, Stucx};
            let ops = [Stlcx, Stucx, Ldlcx, Lducx].map(|c| Some(Op::Context(c, ABS)));
            without_data(absolute(word, ops)?)
        }
        0x25 => absolute(word, [Some(Store(B, ABS)), None, Some(Store(H, ABS)), None]),
        0x45 => absolute(word, [Some(Load(Q, ABS)), None, None, None]),
        0x65 => absolute(word, [Some(Store(Q, ABS)), None, None, None]),
        0x85 => absolute(
            word,
            [Load(W, ABS), Load(D, ABS), Load(A, ABS), Load(Da, ABS)].map(Some),
        ),
        0xA5 => absolute(
            word,
            [Store(W, ABS), Store(D, ABS), Store(A, ABS), Store(Da, ABS)].map(Some),
        ),
        0xC5 => {
            let (op, mut o) = absolute(word, [Some(Op::Lea(ABS)), Some(Op::Lha), None, None])?;
            if op == Op::Lha {
                o.imm = (offset18(word) << 14) as i32;
            }
            Some((op, o))
        }
        0xD5 => {
            let (op, mut o) = absolute(word, [Some(Op::StoreBit), None, None, None])?;
            (o.pos, o.n) = (o.a & 7, o.a >> 3);
            o.a = 0;
            Some((op, o))
        }
        0xE5 => {
            let swap = Op::Atomic(Atomic::SwapW, ABS);
            let ldmst = Op::Atomic(Atomic::Ldmst, ABS);
            absolute(word, [Some(swap), Some(ldmst), None, None])
        }
        0x09 | 0x29 | 0x49 | 0x69 | 0x89 | 0xA9 => base_offset(word),
        0x19 => long_offset(word, Load(W, Mode::Base)),
        0x39 => long_offset(word, Load(Bu, Mode::Base)),
        0x79 => long_offset(word, Load(B, Mode::Base)),
        0x99 => long_offset(word, Load(A, Mode::Base)),
        0xB9 => long_offset(word, Load(Hu, Mode::Base)),
        0xC9 => long_offset(word, Load(H, Mode::Base)),
        0xD9 => long_offset(word, Op::Lea(Mode::Base)),
        0x59 => long_offset(word, Store(W, Mode::Base)),
        0xB5 => long_offset(word, Store(A, Mode::Base)),
        0xE9 => long_offset(word, Store(B, Mode::Base)),
        0xF9 => long_offset(word, Store(H, Mode::Base)),
        0x11 => Some((Op::AddihA, const16(word))),
        0x91 => without_data((Op::MovhA, const16(word))),
        _ => None,
    }
}

/// RLC format.
fn const16(word: u32) -> Operands {
    Operands {
        a: nibble(word, 8),
        c: nibble(word, 28),
        imm: (word >> 12 & 0xFFFF) as i32,
        ..Default::default()
    }
}

/// Accepts an operation that does not use the register field in bits 8 to 11.
fn without_data((op, o): (Op, Operands)) -> Decoded {
    (o.a == 0).then_some((op, o))
}

fn offset18(word: u32) -> u32 {
    (word >> 12 & 15) << 14 | (word >> 22 & 15) << 10 | (word >> 28) << 6 | word >> 16 & 63
}

/// ABS and ABSB formats. The four upper offset bits select the segment, the rest is an offset
/// into its first 16 KB.
fn absolute(word: u32, ops: [Option<Op>; 4]) -> Decoded {
    let offset = offset18(word);
    let o = Operands {
        a: nibble(word, 8),
        imm: ((offset >> 14) << 28 | offset & 0x3FFF) as i32,
        ..Default::default()
    };
    ops[(word >> 26 & 3) as usize].map(|op| (op, o))
}

/// BOL format.
fn long_offset(word: u32, op: Op) -> Decoded {
    let offset = (word >> 22 & 63) << 10 | (word >> 28) << 6 | word >> 16 & 63;
    let o = Operands {
        a: nibble(word, 8),
        b: nibble(word, 12),
        imm: sext(offset, 16),
        ..Default::default()
    };
    Some((op, o))
}

/// BO format. The primary opcode selects the operation group and, in bit 5, the register pair
/// modes. The secondary opcode holds the mode in bits 4 and 5 and the operation in bits 0 to 3.
fn base_offset(word: u32) -> Decoded {
    let pair = word & 0x20 != 0;
    let mode = match (word >> 26 & 3, pair) {
        (0, false) => Mode::PostIncrement,
        (1, false) => Mode::PreIncrement,
        (2, false) => Mode::Short,
        (0, true) => Mode::BitReverse,
        (1, true) => Mode::Circular,
        (2, true) => Mode::Index,
        _ => return None,
    };
    let code = word >> 22 & 15;
    let op = match word & 0xDF {
        0x09 if mode != Mode::Index => Op::Load(load_type(code)?, mode),
        0x89 if mode != Mode::Index => match store_type(code) {
            Some(data) => Op::Store(data, mode),
            None => Op::Cache(cache_operation(code, pair)?, mode),
        },
        0x49 => match (code, mode) {
            (0, _) => Op::Atomic(Atomic::SwapW, mode),
            (2, _) => Op::Atomic(Atomic::SwapmskW, mode),
            (_, Mode::Index) => return None,
            (1, _) => Op::Atomic(Atomic::Ldmst, mode),
            (3, _) => Op::Atomic(Atomic::CmpswapW, mode),
            (4, Mode::Short) => Op::Context(Context::Ldlcx, mode),
            (5, Mode::Short) => Op::Context(Context::Lducx, mode),
            (6, Mode::Short) => Op::Context(Context::Stlcx, mode),
            (7, Mode::Short) => Op::Context(Context::Stucx, mode),
            (8, Mode::Short) => Op::Lea(mode),
            _ => return None,
        },
        _ => return None,
    };
    let o = Operands {
        a: nibble(word, 8),
        b: nibble(word, 12),
        imm: sext((word >> 28) << 6 | word >> 16 & 63, 10),
        ..Default::default()
    };
    let without_offset = matches!(mode, Mode::BitReverse | Mode::Index);
    if without_offset && o.imm != 0 {
        return None;
    }
    match op {
        Op::Cache(..) | Op::Context(..) => without_data((op, o)),
        _ => Some((op, o)),
    }
}

fn load_type(code: u32) -> Option<Data> {
    Some(match code {
        1 => Data::Bu,
        3 => Data::Hu,
        _ => return store_type(code),
    })
}

fn store_type(code: u32) -> Option<Data> {
    Some(match code {
        0 => Data::B,
        2 => Data::H,
        4 => Data::W,
        5 => Data::D,
        6 => Data::A,
        7 => Data::Da,
        8 => Data::Q,
        _ => return None,
    })
}

/// The operations by cache index exist only with a single base register.
fn cache_operation(code: u32, pair: bool) -> Option<Cache> {
    Some(match (code, pair) {
        (0xA, false) => Cache::IndexI,
        (0xB, false) => Cache::IndexW,
        (0xC, _) => Cache::AddressW,
        (0xD, _) => Cache::AddressWi,
        (0xE, _) => Cache::AddressI,
        (0xF, false) => Cache::IndexWi,
        _ => return None,
    })
}

/// RR format with address registers.
fn address_register(word: u32) -> Decoded {
    let o = Operands {
        a: nibble(word, 8),
        b: nibble(word, 12),
        c: nibble(word, 28),
        n: (word >> 16 & 3) as u8,
        ..Default::default()
    };
    let op = match word >> 20 & 0xFF {
        0x00 => Op::MovAa,
        0x01 => Op::AddA,
        0x02 => Op::SubA,
        0x40 => Op::EqA,
        0x41 => Op::NeA,
        0x42 => Op::LtA,
        0x43 => Op::GeA,
        0x48 => Op::EqzA,
        0x49 => Op::NezA,
        0x4C => Op::MovD,
        0x60 => Op::AddscA,
        0x62 => Op::AddscAt,
        0x63 => Op::MovA,
        _ => return None,
    };
    let unused_is_zero = word >> 18 & 3 == 0
        && (o.n == 0 || op == Op::AddscA)
        && match op {
            Op::MovAa | Op::MovD | Op::MovA => o.a == 0,
            Op::EqzA | Op::NezA => o.b == 0,
            _ => true,
        };
    unused_is_zero.then_some((op, o))
}
