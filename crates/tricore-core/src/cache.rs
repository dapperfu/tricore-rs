use crate::quick::{self, Quick};
use tricore_isa::{Insn, Op};
use tricore_isa_flow::Op as Flow;

const LINES: usize = 1 << 14;
/// Blocks of 256 bytes. A write looks for decoded instructions only if its block holds code.
const BLOCK_SHIFT: u32 = 8;
const BLOCKS: usize = 1 << 16;

/// Fills empty lines.
const NONE: Insn = Insn {
    op: Op::Flow(Flow::Nop),
    operands: tricore_base::Operands {
        a: 0,
        b: 0,
        c: 0,
        d: 0,
        n: 0,
        pos: 0,
        width: 0,
        imm: 0,
    },
    len: 2,
};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Line {
    /// Physical address with bit 0 set, or 0 when empty. Instructions have even addresses.
    tag: u32,
    pub class: Class,
    /// Index of the handler for `Class::Transfer`.
    pub transfer: u8,
    pub insn: Insn,
    pub quick: Quick,
}

/// What an instruction can reach, which decides how much has to be looked at after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// Registers only, with a handler.
    Quick,
    /// A frequent load or store.
    Transfer,
    /// General registers and PSW only.
    Plain,
    /// Also the FPU traps, while they are on.
    Float,
    /// A branch without memory access.
    Branch,
    /// The bus.
    Memory,
    /// Core registers, interrupts or the state of the CPU.
    Special,
}

fn class(insn: &Insn) -> Class {
    use Flow::*;
    match insn.op {
        Op::Alu(_) | Op::Bits(_) | Op::Mac(_) => Class::Plain,
        Op::Fpu(_) => Class::Float,
        Op::Mem(_) => Class::Memory,
        Op::Flow(op) => match op {
            J | Ja | Ji | Jl | Jla | Jli | Jump(_) | JumpConst(_) | JzD | JnzD | Jgez | Jgtz
            | Jlez | Jltz | JzT | JnzT | JeqA | JneA | JzA | JnzA | Loop | Loopu => Class::Branch,
            Call | Calla | Calli | Fcall | Fcalla | Fcalli | Ret | Fret => Class::Memory,
            Nop | Isync | Dsync => Class::Plain,
            _ => Class::Special,
        },
    }
}

/// Decoded instructions by physical address.
///
/// Purpose: Avoid the bus and the decoder for code that ran before.
/// Constraints: It is always coherent, unlike the program cache of the chip, where software has
/// to invalidate changed code. Writes by other masters must be reported to `forget`.
/// Requirements: None
/// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
#[derive(Clone, Debug)]
pub(crate) struct DecodeCache {
    lines: Box<[Line; LINES]>,
    code: Box<[u64; BLOCKS / 64]>,
}

/// An array on the heap. `Box::new` can build it on the stack first, which is small on Windows.
fn boxed<T: Clone, const N: usize>(value: T) -> Box<[T; N]> {
    match vec![value; N].into_boxed_slice().try_into() {
        Ok(array) => array,
        Err(_) => unreachable!("the length is N"),
    }
}

impl Default for DecodeCache {
    fn default() -> Self {
        let empty = Line {
            tag: 0,
            class: Class::Special,
            transfer: 0,
            insn: NONE,
            quick: quick::none,
        };
        DecodeCache {
            lines: boxed(empty),
            code: boxed(0),
        }
    }
}

/// The cached segments 8 and 9 show the same memory as the non-cached segments A and B.
pub(crate) const fn physical(addr: u32) -> u32 {
    if addr >> 30 == 2 {
        addr | 1 << 29
    } else {
        addr
    }
}

const fn slot(addr: u32) -> usize {
    (addr >> 1) as usize % LINES
}

/// Bit of a block. The segment is mixed in to keep scratchpad data apart from flash code.
const fn block(addr: u32) -> (usize, u64) {
    let n = (addr >> BLOCK_SHIFT ^ addr >> 16 & 0xF000) as usize % BLOCKS;
    (n / 64, 1 << (n % 64))
}

impl DecodeCache {
    #[inline]
    pub fn get(&self, addr: u32) -> Option<Insn> {
        let line = &self.lines[slot(addr)];
        if line.tag == addr | 1 {
            Some(line.insn)
        } else {
            None
        }
    }

    /// Like `get`, with the class.
    #[inline(always)]
    pub fn line(&self, addr: u32) -> Option<&Line> {
        let line = &self.lines[slot(addr)];
        (line.tag == addr | 1).then_some(line)
    }

    pub fn insert(&mut self, addr: u32, insn: Insn) {
        let (quick, transfer) = (quick::choose(insn.op), quick::transfer(insn.op));
        let class = if transfer.is_some() {
            Class::Transfer
        } else if quick.is_some() {
            Class::Quick
        } else {
            class(&insn)
        };
        self.lines[slot(addr)] = Line {
            tag: addr | 1,
            class,
            transfer: transfer.unwrap_or(0),
            insn,
            quick: quick.unwrap_or(quick::none),
        };
        for a in [addr, addr.wrapping_add(u32::from(insn.len) - 1)] {
            let (word, bit) = block(a);
            self.code[word] |= bit;
        }
    }

    #[inline]
    fn has_code(&self, addr: u32) -> bool {
        let (word, bit) = block(addr);
        self.code[word] & bit != 0
    }

    /// Forgets the instructions that a write of up to 8 bytes can have changed.
    #[inline]
    pub fn written(&mut self, addr: u32, len: u32) {
        let last = addr.wrapping_add(len - 1);
        if self.has_code(addr) || (addr ^ last) >> BLOCK_SHIFT != 0 && self.has_code(last) {
            self.forget(addr, len);
        }
    }

    /// Like `written`, for 64 bytes at a multiple of 64.
    #[inline]
    pub fn area_written(&mut self, addr: u32) {
        if self.has_code(addr) {
            self.forget(addr, 64);
        }
    }

    /// Like `written`, for a write of any length.
    pub fn forget(&mut self, addr: u32, len: u32) {
        if len as usize > LINES {
            *self = Self::default();
            return;
        }
        // A 32-bit instruction can start one halfword before the write.
        let first = (addr & !1).wrapping_sub(2);
        for n in 0..=len / 2 + 1 {
            let a = first.wrapping_add(2 * n);
            let line = &mut self.lines[slot(a)];
            if line.tag == a | 1 {
                line.tag = 0;
            }
        }
    }
}
