use crate::address::{Target, even, resolve, writable};
use crate::op::{Atomic, Cache, Context, Data, Mode, Op};
use tricore_base::{Env, Flow, Operands, Regs, Trap};
use tricore_memory::Width;

const SUPERVISOR: u32 = 2;

/// Executes one operation. `len` is the instruction length in bytes.
///
/// The traps for a global address register without PSW.GW and for an odd register of a pair are
/// described in volume 1, which is not available. They come from knowledge of the architecture.
///
/// Reference: TC1.6.2 architecture manual volume 2, chapter 3.1, the pages of each instruction
#[inline(always)]
pub fn execute<E: Env + ?Sized>(
    op: Op,
    o: &Operands,
    _len: u32,
    regs: &mut Regs,
    env: &mut E,
) -> Result<Flow, Trap> {
    let a = |r: u8| usize::from(r & 15);
    match op {
        Op::Load(data, mode) => load(data, mode, o, regs, env)?,
        Op::Store(data, mode) => store(data, mode, o, regs, env)?,
        Op::StoreBit => store_bit(o, regs, env)?,
        Op::Atomic(kind, mode) => atomic(kind, mode, o, regs, env)?,
        Op::Cache(kind, mode) => cache(kind, mode, o, regs)?,
        Op::Context(kind, mode) => context(kind, mode, o, regs, env)?,
        Op::Lea(mode) => {
            let address = resolve(mode, o, regs)?.address;
            set_address(regs, o.a, address)?;
        }
        Op::Lha => set_address(regs, o.a, o.imm as u32)?,
        Op::MovA => set_address(regs, o.c, regs.d[a(o.b)])?,
        Op::MovAConst => set_address(regs, o.c, o.imm as u32)?,
        Op::MovAa => set_address(regs, o.c, regs.a[a(o.b)])?,
        Op::MovD => regs.d[a(o.c)] = regs.a[a(o.b)],
        Op::MovhA => set_address(regs, o.c, (o.imm as u32) << 16)?,
        Op::AddA | Op::AddATwo => {
            let sum = regs.a[a(o.a)].wrapping_add(regs.a[a(o.b)]);
            set_address(regs, o.c, sum)?;
        }
        Op::AddAConst => set_address(regs, o.c, regs.a[a(o.a)].wrapping_add_signed(o.imm))?,
        Op::SubA => {
            let difference = regs.a[a(o.a)].wrapping_sub(regs.a[a(o.b)]);
            set_address(regs, o.c, difference)?;
        }
        Op::SubSp => set_address(regs, o.c, regs.a[a(o.a)].wrapping_sub(o.imm as u32))?,
        Op::AddihA => {
            let sum = regs.a[a(o.a)].wrapping_add((o.imm as u32) << 16);
            set_address(regs, o.c, sum)?;
        }
        Op::AddscA => {
            let sum = regs.a[a(o.b)].wrapping_add(regs.d[a(o.a)] << (o.n & 3));
            set_address(regs, o.c, sum)?;
        }
        Op::AddscAt => {
            // A signed bit index, reduced to the word that holds the bit.
            let bytes = regs.d[a(o.a)] as i32 >> 3;
            set_address(regs, o.c, regs.a[a(o.b)].wrapping_add_signed(bytes) & !3)?;
        }
        Op::EqA => regs.d[a(o.c)] = u32::from(regs.a[a(o.a)] == regs.a[a(o.b)]),
        Op::NeA => regs.d[a(o.c)] = u32::from(regs.a[a(o.a)] != regs.a[a(o.b)]),
        Op::LtA => regs.d[a(o.c)] = u32::from(regs.a[a(o.a)] < regs.a[a(o.b)]),
        Op::GeA => regs.d[a(o.c)] = u32::from(regs.a[a(o.a)] >= regs.a[a(o.b)]),
        Op::EqzA => regs.d[a(o.c)] = u32::from(regs.a[a(o.a)] == 0),
        Op::NezA => regs.d[a(o.c)] = u32::from(regs.a[a(o.a)] != 0),
    }
    Ok(Flow::Next)
}

fn set_address(regs: &mut Regs, register: u8, value: u32) -> Result<(), Trap> {
    writable(regs, register)?;
    regs.a[usize::from(register & 15)] = value;
    Ok(())
}

/// Access size, and the size of the parts when a circular buffer wraps inside the access.
///
/// Data registers transfer in half words there. Address registers are only word-aligned.
const fn layout(data: Data) -> (Width, Width) {
    match data {
        Data::B | Data::Bu => (Width::Byte, Width::Byte),
        Data::H | Data::Hu | Data::Q => (Width::Half, Width::Half),
        Data::W => (Width::Word, Width::Half),
        Data::D => (Width::Double, Width::Half),
        Data::A => (Width::Word, Width::Word),
        Data::Da => (Width::Double, Width::Word),
    }
}

fn split(target: &Target, width: Width, part: Width) -> bool {
    width != part && target.wraps(width.bytes())
}

fn read<E: Env + ?Sized>(
    target: &Target,
    (width, part): (Width, Width),
    regs: &Regs,
    env: &mut E,
) -> Result<u64, Trap> {
    if !split(target, width, part) {
        return env.read(regs, target.address, width);
    }
    let mut value = 0;
    for offset in (0..width.bytes()).step_by(part.bytes() as usize) {
        value |= env.read(regs, target.part(offset), part)? << (8 * offset);
    }
    Ok(value)
}

fn write<E: Env + ?Sized>(
    target: &Target,
    (width, part): (Width, Width),
    value: u64,
    regs: &Regs,
    env: &mut E,
) -> Result<(), Trap> {
    if !split(target, width, part) {
        return env.write(regs, target.address, width, value);
    }
    for offset in (0..width.bytes()).step_by(part.bytes() as usize) {
        let data = value >> (8 * offset) & part.mask();
        env.write(regs, target.part(offset), part, data)?;
    }
    Ok(())
}

/// The manual leaves a load into its own base register with an increment undefined. The
/// increment wins here.
/// Reference: TC1.6.2 architecture manual volume 2, pages 3-153 and 3-162
#[inline(always)]
pub fn load<E: Env + ?Sized>(
    data: Data,
    mode: Mode,
    o: &Operands,
    regs: &mut Regs,
    env: &mut E,
) -> Result<(), Trap> {
    if matches!(data, Data::D | Data::Da) {
        even(o.a)?;
    }
    if matches!(data, Data::A | Data::Da) {
        writable(regs, o.a)?;
    }
    let r = usize::from(o.a & 15);
    if let Some((address, step)) = simple(mode, o, regs) {
        // The same as below, with a constant width for the memory.
        match data {
            Data::W => regs.d[r] = env.read(regs, address, Width::Word)? as u32,
            Data::A => regs.a[r] = env.read(regs, address, Width::Word)? as u32,
            Data::B => regs.d[r] = env.read(regs, address, Width::Byte)? as u8 as i8 as u32,
            Data::H => regs.d[r] = env.read(regs, address, Width::Half)? as u16 as i16 as u32,
            Data::Bu => regs.d[r] = env.read(regs, address, Width::Byte)? as u32,
            Data::Hu => regs.d[r] = env.read(regs, address, Width::Half)? as u32,
            Data::D => {
                let value = env.read(regs, address, Width::Double)?;
                regs.set_e(o.a, value);
            }
            _ => return load_any(data, mode, o, regs, env),
        }
        if let Some(moved) = step {
            regs.a[usize::from(o.b & 15)] = moved;
        }
        return Ok(());
    }
    load_any(data, mode, o, regs, env)
}

/// Purpose: Give the address and the new base register of the modes that need no check. `None`
/// leaves it to `resolve`.
/// Requirements: None
/// Plans: 38@plans/20270101_152202_faster-cpu-execution.md
#[inline(always)]
fn simple(mode: Mode, o: &Operands, regs: &Regs) -> Option<(u32, Option<u32>)> {
    let base = regs.a[usize::from(o.b & 15)];
    let moved = base.wrapping_add_signed(o.imm);
    match mode {
        Mode::Short | Mode::Base | Mode::Register => Some((moved, None)),
        Mode::PostIncrement | Mode::PostStep if writable(regs, o.b).is_ok() => {
            Some((base, Some(moved)))
        }
        Mode::PreIncrement if writable(regs, o.b).is_ok() => Some((moved, Some(moved))),
        Mode::Absolute => Some((o.imm as u32, None)),
        _ => None,
    }
}

fn load_any<E: Env + ?Sized>(
    data: Data,
    mode: Mode,
    o: &Operands,
    regs: &mut Regs,
    env: &mut E,
) -> Result<(), Trap> {
    let r = usize::from(o.a & 15);
    let target = resolve(mode, o, regs)?;
    let value = read(&target, layout(data), regs, env)?;
    let word = value as u32;
    match data {
        Data::B => regs.d[r] = word as u8 as i8 as u32,
        Data::H => regs.d[r] = word as u16 as i16 as u32,
        Data::Bu | Data::Hu | Data::W => regs.d[r] = word,
        Data::Q => regs.d[r] = word << 16,
        Data::D => regs.set_e(o.a, value),
        Data::A => regs.a[r] = word,
        Data::Da => regs.set_p(o.a, value),
    }
    target.commit(regs);
    Ok(())
}

#[inline(always)]
pub fn store<E: Env + ?Sized>(
    data: Data,
    mode: Mode,
    o: &Operands,
    regs: &mut Regs,
    env: &mut E,
) -> Result<(), Trap> {
    if matches!(data, Data::D | Data::Da) {
        even(o.a)?;
    }
    let r = usize::from(o.a & 15);
    if let Some((address, step)) = simple(mode, o, regs) {
        match data {
            Data::W => env.write(regs, address, Width::Word, regs.d[r].into())?,
            Data::A => env.write(regs, address, Width::Word, regs.a[r].into())?,
            Data::B | Data::Bu => {
                env.write(regs, address, Width::Byte, u64::from(regs.d[r] & 0xFF))?;
            }
            Data::H | Data::Hu => {
                env.write(regs, address, Width::Half, u64::from(regs.d[r] & 0xFFFF))?;
            }
            Data::D => env.write(regs, address, Width::Double, regs.e(o.a))?,
            _ => return store_any(data, mode, o, regs, env),
        }
        if let Some(moved) = step {
            regs.a[usize::from(o.b & 15)] = moved;
        }
        return Ok(());
    }
    store_any(data, mode, o, regs, env)
}

fn store_any<E: Env + ?Sized>(
    data: Data,
    mode: Mode,
    o: &Operands,
    regs: &mut Regs,
    env: &mut E,
) -> Result<(), Trap> {
    let r = usize::from(o.a & 15);
    let target = resolve(mode, o, regs)?;
    let value = match data {
        Data::B | Data::Bu => u64::from(regs.d[r] & 0xFF),
        Data::H | Data::Hu => u64::from(regs.d[r] & 0xFFFF),
        Data::W => u64::from(regs.d[r]),
        Data::Q => u64::from(regs.d[r] >> 16),
        Data::D => regs.e(o.a),
        Data::A => u64::from(regs.a[r]),
        Data::Da => regs.p(o.a),
    };
    write(&target, layout(data), value, regs, env)?;
    target.commit(regs);
    Ok(())
}

/// Rationale: The access is one byte wide, so write-1-to-clear flags in the other bytes of a
/// peripheral register keep their state. The core runs the pair of accesses without a break.
fn store_bit<E: Env + ?Sized>(o: &Operands, regs: &Regs, env: &mut E) -> Result<(), Trap> {
    let address = o.imm as u32;
    let old = env.read(regs, address, Width::Byte)?;
    let data = old & !(1 << o.pos) | u64::from(o.n) << o.pos;
    env.write(regs, address, Width::Byte, data)
}

/// CMPSWAP.W has the new value in the low and the expected one in the high register. LDMST and
/// SWAPMSK.W have value and mask.
/// Reference: TC1.6.2 architecture manual volume 2, pages 3-75, 3-174, 3-383 and 3-385
fn atomic<E: Env + ?Sized>(
    kind: Atomic,
    mode: Mode,
    o: &Operands,
    regs: &mut Regs,
    env: &mut E,
) -> Result<(), Trap> {
    if kind != Atomic::SwapW {
        even(o.a)?;
    }
    let target = resolve(mode, o, regs)?;
    let r = usize::from(o.a & 15);
    let (value, high) = (regs.d[r], regs.d[r | 1]);
    let old = env.modify(regs, target.address, &mut |old| match kind {
        Atomic::SwapW => value,
        Atomic::SwapmskW | Atomic::Ldmst => old & !high | value & high,
        Atomic::CmpswapW if old == high => value,
        Atomic::CmpswapW => old,
    })?;
    if kind != Atomic::Ldmst {
        regs.d[r] = old;
    }
    target.commit(regs);
    Ok(())
}

/// No cache is modeled, so memory is always up to date. Only the privilege check and the
/// pointer update remain. The protection check of the address of CACHEI.W and CACHEI.WI is
/// missing, because its rules are in volume 1.
///
/// Reference: TC1.6.2 architecture manual volume 2, table 14 and pages 3-47 to 3-58
fn cache(kind: Cache, mode: Mode, o: &Operands, regs: &mut Regs) -> Result<(), Trap> {
    // These discard modified lines without writing them back.
    let privileged = matches!(kind, Cache::AddressI | Cache::IndexI);
    if privileged && regs.psw.io() != SUPERVISOR {
        return Err(Trap::PRIV);
    }
    resolve(mode, o, regs)?.commit(regs);
    Ok(())
}

/// A general register in a context save area.
#[derive(Clone, Copy)]
enum Slot {
    A(u8),
    D(u8),
}

impl Slot {
    fn get(self, regs: &Regs) -> u32 {
        match self {
            Slot::A(n) => regs.a[usize::from(n & 15)],
            Slot::D(n) => regs.d[usize::from(n & 15)],
        }
    }
    fn set(self, regs: &mut Regs, value: u32) {
        match self {
            Slot::A(n) => regs.a[usize::from(n & 15)] = value,
            Slot::D(n) => regs.d[usize::from(n & 15)] = value,
        }
    }
}

/// Words 2 to 15 of each context. Word 0 is PCXI, word 1 is A11 (lower) or PSW (upper). The
/// explicit loads skip those two.
const LOWER: [Slot; 14] = {
    use Slot::{A, D};
    [
        A(2),
        A(3),
        D(0),
        D(1),
        D(2),
        D(3),
        A(4),
        A(5),
        A(6),
        A(7),
        D(4),
        D(5),
        D(6),
        D(7),
    ]
};
const UPPER: [Slot; 14] = {
    use Slot::{A, D};
    [
        A(10),
        A(11),
        D(8),
        D(9),
        D(10),
        D(11),
        A(12),
        A(13),
        A(14),
        A(15),
        D(12),
        D(13),
        D(14),
        D(15),
    ]
};
const CONTEXT_BYTES: u32 = 64;

/// These use data accesses at an address from the program, unlike CALL or SVLCX. So failures
/// are data traps and the free list is not involved. The manual forbids peripheral space but
/// does not name a trap, so nothing checks that here.
/// Reference: TC1.6.2 architecture manual volume 2, page 2-22 for the alignment, pages 3-173,
/// 3-176, 3-369 and 3-370
fn context<E: Env + ?Sized>(
    kind: Context,
    mode: Mode,
    o: &Operands,
    regs: &mut Regs,
    env: &mut E,
) -> Result<(), Trap> {
    let address = resolve(mode, o, regs)?.address;
    if address % CONTEXT_BYTES != 0 {
        return Err(Trap::ALN);
    }
    let (slots, second) = match kind {
        Context::Ldlcx | Context::Stlcx => (&LOWER, regs.a[11]),
        Context::Lducx | Context::Stucx => (&UPPER, regs.psw.0),
    };
    let addresses = (address..).step_by(4);
    if matches!(kind, Context::Ldlcx | Context::Lducx) {
        let mut values = [0; 14];
        for (value, at) in values.iter_mut().zip(addresses.skip(2)) {
            *value = env.read(regs, at, Width::Word)? as u32;
        }
        for (slot, value) in slots.iter().zip(values) {
            slot.set(regs, value);
        }
    } else {
        let values = [regs.pcxi, second]
            .into_iter()
            .chain(slots.iter().map(|s| s.get(regs)));
        for (value, at) in values.zip(addresses) {
            env.write(regs, at, Width::Word, u64::from(value))?;
        }
    }
    Ok(())
}
