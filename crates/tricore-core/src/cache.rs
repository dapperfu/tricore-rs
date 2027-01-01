use tricore_isa::Insn;

const LINES: usize = 1 << 14;
/// Blocks of 256 bytes. A write looks for decoded instructions only if its block holds code.
const BLOCK_SHIFT: u32 = 8;
const BLOCKS: usize = 1 << 16;

#[derive(Clone, Copy, Debug)]
struct Line {
    /// Physical address with bit 0 set, or 0 when empty. Instructions have even addresses.
    tag: u32,
    insn: Option<Insn>,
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
    lines: Box<[Line]>,
    code: Box<[u64]>,
}

impl Default for DecodeCache {
    fn default() -> Self {
        let empty = Line { tag: 0, insn: None };
        DecodeCache {
            lines: vec![empty; LINES].into(),
            code: vec![0; BLOCKS / 64].into(),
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
            line.insn
        } else {
            None
        }
    }

    pub fn insert(&mut self, addr: u32, insn: Insn) {
        self.lines[slot(addr)] = Line {
            tag: addr | 1,
            insn: Some(insn),
        };
        for a in [addr, addr.wrapping_add(u32::from(insn.len) - 1)] {
            let (word, bit) = block(a);
            self.code[word] |= bit;
        }
    }

    fn has_code(&self, addr: u32) -> bool {
        let (word, bit) = block(addr);
        self.code[word] & bit != 0
    }

    /// Forgets the instructions that a write of up to 8 bytes can have changed.
    #[inline]
    pub fn written(&mut self, addr: u32, len: u32) {
        let last = addr.wrapping_add(len - 1);
        if self.has_code(addr) || self.has_code(last) {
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
