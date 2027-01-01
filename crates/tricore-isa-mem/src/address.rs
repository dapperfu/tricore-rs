use crate::op::Mode;
use tricore_base::{Operands, Regs, Trap};

/// Effective address of an access and the register update that its addressing mode makes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub address: u32,
    buffer: Option<Buffer>,
    update: Option<(u8, u32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Buffer {
    base: u32,
    index: u32,
    length: u32,
}

impl Target {
    /// Address of the part at byte `offset` of an access. Only a circular buffer wraps.
    pub fn part(&self, offset: u32) -> u32 {
        match self.buffer {
            Some(b) if offset > 0 => b.base.wrapping_add((b.index + offset) % b.length),
            _ => self.address.wrapping_add(offset),
        }
    }

    /// An access of `bytes` passes the end of the circular buffer.
    pub fn wraps(&self, bytes: u32) -> bool {
        self.buffer.is_some_and(|b| b.index + bytes > b.length)
    }

    /// Writes the base or index register back. Called after the access succeeded.
    pub fn commit(&self, regs: &mut Regs) {
        if let Some((register, value)) = self.update {
            regs.a[usize::from(register & 15)] = value;
        }
    }
}

/// Checks a write to an address register.
pub fn writable(regs: &Regs, register: u8) -> Result<(), Trap> {
    if matches!(register, 0 | 1 | 8 | 9) && !regs.psw.gw() {
        return Err(Trap::GRWP);
    }
    Ok(())
}

/// Checks the register number of a pair.
pub fn even(register: u8) -> Result<(), Trap> {
    if register & 1 == 0 {
        Ok(())
    } else {
        Err(Trap::OPD)
    }
}

/// Resolves an addressing mode without changing registers.
///
/// Purpose: Every memory operation of the group gets its address and pointer update here.
/// Rationale: The access can trap after the address is known, so the update is only returned.
/// Assumptions: The layout of the circular pair (base, index in the low half, length in the
/// high half) is that of `Ifx_CircularBuffer`. The bit-reverse pair (index low, modifier high)
/// and the index arithmetic are from knowledge of the architecture; its manual is not
/// available locally.
/// Requirements: None
/// Plans: 42@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: illd_release_tc3x, Ifx_CircularBuffer.h and Ifx_CircularBuffer.c
pub fn resolve(mode: Mode, o: &Operands, regs: &Regs) -> Result<Target, Trap> {
    let base = regs.a[usize::from(o.b & 15)];
    let moved = base.wrapping_add_signed(o.imm);
    let plain = |address, update| Target {
        address,
        buffer: None,
        update,
    };
    let target = match mode {
        Mode::Absolute => plain(o.imm as u32, None),
        Mode::Short | Mode::Base | Mode::Register => plain(moved, None),
        Mode::PostIncrement | Mode::PostStep => plain(base, Some((o.b, moved))),
        Mode::PreIncrement => plain(moved, Some((o.b, moved))),
        Mode::Circular => circular(base, o, regs)?,
        Mode::BitReverse => {
            even(o.b)?;
            let (index, modifier) = pair(o, regs);
            let next = reverse(reverse(index).wrapping_add(reverse(modifier)));
            plain(
                base.wrapping_add(index),
                Some((o.b | 1, modifier << 16 | next)),
            )
        }
        Mode::Index => {
            return Err(Trap::Unsupported(
                "index addressing mode [P+i]: the architecture manual is not available".into(),
            ));
        }
    };
    if let Some((register, _)) = target.update {
        writable(regs, register)?;
    }
    Ok(target)
}

fn circular(base: u32, o: &Operands, regs: &Regs) -> Result<Target, Trap> {
    even(o.b)?;
    let (index, length) = pair(o, regs);
    if length == 0 {
        return Err(Trap::Unsupported("circular buffer of length zero".into()));
    }
    let moved = index as i32 + o.imm;
    let next = if moved < 0 {
        moved.wrapping_add_unsigned(length) as u32
    } else {
        moved as u32 % length
    };
    Ok(Target {
        address: base.wrapping_add(index),
        buffer: Some(Buffer {
            base,
            index,
            length,
        }),
        update: Some((o.b | 1, length << 16 | next & 0xFFFF)),
    })
}

/// Low and high half of the second register of the base pair.
fn pair(o: &Operands, regs: &Regs) -> (u32, u32) {
    let value = regs.a[usize::from(o.b & 15 | 1)];
    (value & 0xFFFF, value >> 16)
}

/// Reverses the order of the low 16 bits.
fn reverse(value: u32) -> u32 {
    u32::from((value as u16).reverse_bits())
}
