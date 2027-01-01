//! Context save areas, and the entry to traps and interrupts.
//!
//! The order of the checks and the layout of the save areas follow volume 2 of the TC1.6.2
//! architecture manual. The state at the entry to a handler and the trap numbers belong to
//! volume 1, which is not available; they follow TC1.6.2 as known to the author of this module.
//! The bit fields follow the device header.
//!
//! Every operation does its memory accesses first and changes registers only when all of them
//! succeeded. A failed operation therefore leaves the registers and the lists as they were.
//!
//! Reference: TC1.6.2 architecture manual volume 2, page 1-9 for the call depth, pages 3-43, 3-63,
//! 3-317, 3-319, 3-321, 3-322 and 3-382; iLLD Infra/Sfr/TC37x/IfxCpu_regdef.h, PCXI, PSW, ICR,
//! SYSCON, FCX, LCX, BIV, BTV
use tricore_base::{Env, Icr, Psw, Regs, Trap, TrapClass};

const FCD: u8 = 1;
const FCU: u8 = 4;

/// The free context list is empty.
pub const TRAP_FCU: Trap = Trap::new(TrapClass::Context, FCU);
/// Call depth overflow.
pub const TRAP_CDO: Trap = Trap::new(TrapClass::Context, 2);
/// Call depth underflow.
pub const TRAP_CDU: Trap = Trap::new(TrapClass::Context, 3);
/// The previous context list is empty.
pub const TRAP_CSU: Trap = Trap::new(TrapClass::Context, 5);
/// The previous context is of the other type.
pub const TRAP_CTYP: Trap = Trap::new(TrapClass::Context, 6);
/// RFE with a call depth that is not zero.
pub const TRAP_NEST: Trap = Trap::new(TrapClass::Context, 7);

/// Segment and offset of a context link, as in FCX, LCX and PCXI.
const LINK: u32 = 0x000F_FFFF;
const SUPERVISOR: u32 = 2;
/// Sticky flag in SYSCON: an FCD trap occurred.
const SYSCON_FCDSF: u32 = 1 << 0;
const SYSCON_IS: u32 = 1 << 3;
const SYSCON_TS: u32 = 1 << 4;
/// RET restores the rounding mode.
const COMPAT_RM: u32 = 1 << 3;
const PSW_RM: u32 = 3 << 24;
const PSW_S: u32 = 1 << 14;
const STACK: usize = 10;
const LINK_REGISTER: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Lower,
    Upper,
}

#[derive(Clone, Copy)]
enum Slot {
    Psw,
    A(usize),
    D(usize),
}

/// Words 1 to 15 of a save area. Word 0 is the link.
const UPPER: [Slot; 15] = {
    use Slot::{A, D, Psw};
    [
        Psw,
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
const LOWER: [Slot; 15] = {
    use Slot::{A, D};
    [
        A(11),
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

impl Kind {
    const fn slots(self) -> &'static [Slot; 15] {
        match self {
            Kind::Lower => &LOWER,
            Kind::Upper => &UPPER,
        }
    }
}

/// PCXI in the TC1.6.2 layout.
#[derive(Clone, Copy)]
struct Pcxi(u32);

impl Pcxi {
    fn new(link: u32, kind: Kind, icr: Icr) -> Self {
        let upper = u32::from(kind == Kind::Upper);
        Pcxi(link & LINK | upper << 20 | u32::from(icr.ie()) << 21 | icr.ccpn() << 22)
    }
    const fn link(self) -> u32 {
        self.0 & LINK
    }
    const fn kind(self) -> Kind {
        if self.0 >> 20 & 1 == 0 {
            Kind::Lower
        } else {
            Kind::Upper
        }
    }
    const fn pie(self) -> bool {
        self.0 >> 21 & 1 != 0
    }
    const fn pcpn(self) -> u32 {
        self.0 >> 22 & 0xFF
    }
}

/// Effective address of a save area: the segment goes to the top, the offset counts 64 bytes.
const fn area(link: u32) -> u32 {
    (link >> 16 & 0xF) << 28 | (link & 0xFFFF) << 6
}

/// Whether a save took the save area that LCX points to, so that the FCD trap follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub(crate) enum FreeList {
    Enough,
    Depleted,
}

/// Purpose: Build the content of a save area for one write.
/// Requirements: None
/// Plans: 38@plans/20270101_152202_faster-cpu-execution.md
fn image(kind: Kind, regs: &Regs) -> [u8; 64] {
    let (a, d) = (&regs.a, &regs.d);
    let words = match kind {
        Kind::Upper => [
            regs.pcxi, regs.psw.0, a[10], a[11], d[8], d[9], d[10], d[11], a[12], a[13], a[14],
            a[15], d[12], d[13], d[14], d[15],
        ],
        Kind::Lower => [
            regs.pcxi, a[11], a[2], a[3], d[0], d[1], d[2], d[3], a[4], a[5], a[6], a[7], d[4],
            d[5], d[6], d[7],
        ],
    };
    let mut bytes = [0; 64];
    for (cell, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *cell = word.to_le_bytes();
    }
    bytes
}

/// Saves a context word by word, where the memory can refuse one of them.
fn save_words<E: Env + ?Sized>(
    kind: Kind,
    base: u32,
    next: u32,
    regs: &Regs,
    env: &mut E,
) -> Result<(), Trap> {
    env.write_context(base, regs.pcxi)?;
    for (slot, offset) in kind.slots().iter().zip((4..).step_by(4)) {
        let value = match *slot {
            Slot::Psw => regs.psw.0,
            Slot::A(n) => regs.a[n],
            Slot::D(n) => regs.d[n],
        };
        // A partly written area is still free, so its link must lead to the rest of the list.
        if let Err(trap) = env.write_context(base + offset, value) {
            env.write_context(base, next)?;
            return Err(trap);
        }
    }
    Ok(())
}

/// Saves a context in the first free save area and links it to the previous contexts.
pub(crate) fn save<E: Env + ?Sized>(
    kind: Kind,
    regs: &mut Regs,
    env: &mut E,
) -> Result<FreeList, Trap> {
    let used = regs.fcx & LINK;
    if used == 0 {
        return Err(TRAP_FCU);
    }
    let base = area(used);
    let next = env.read_context(base)?;
    if !env.write_context_area(base, &image(kind, regs)) {
        save_words(kind, base, next, regs, env)?;
    }
    regs.pcxi = Pcxi::new(used, kind, regs.icr).0;
    regs.fcx = regs.fcx & !LINK | next & LINK;
    Ok(if used == regs.lcx & LINK {
        FreeList::Depleted
    } else {
        FreeList::Enough
    })
}

/// Restores the previous context and puts its save area at the head of the free list. For an
/// upper context this includes PSW.
pub(crate) fn restore<E: Env + ?Sized>(
    kind: Kind,
    regs: &mut Regs,
    env: &mut E,
) -> Result<(), Trap> {
    check_previous(kind, regs)?;
    let used = Pcxi(regs.pcxi).link();
    let base = area(used);
    let mut area = [0; 16];
    if let Some(bytes) = env.read_context_area(base) {
        for (word, cell) in area.iter_mut().zip(bytes.as_chunks::<4>().0) {
            *word = u32::from_le_bytes(*cell);
        }
    } else {
        for (word, offset) in area.iter_mut().zip((0..).step_by(4)) {
            *word = env.read_context(base + offset)?;
        }
    }
    let [previous, words @ ..] = area;
    env.write_context(base, regs.fcx)?;
    for (slot, word) in kind.slots().iter().zip(words) {
        match *slot {
            Slot::Psw => regs.psw = Psw(word),
            Slot::A(n) => regs.a[n] = word,
            Slot::D(n) => regs.d[n] = word,
        }
    }
    regs.fcx = regs.fcx & !LINK | used;
    regs.pcxi = previous;
    Ok(())
}

fn check_previous(kind: Kind, regs: &Regs) -> Result<(), Trap> {
    let pcxi = Pcxi(regs.pcxi);
    if pcxi.link() == 0 {
        Err(TRAP_CSU)
    } else if pcxi.kind() != kind {
        Err(TRAP_CTYP)
    } else {
        Ok(())
    }
}

/// Mask of the count in PSW.CDC. The leading ones select its width: 0cccccc, 10ccccc and so on
/// to 111110c. 1111110 has no count and traps every call. `None` is 1111111, counting off.
const fn count_mask(cdc: u32) -> Option<u32> {
    let ones = (cdc << 25).leading_ones();
    if ones >= 7 {
        None
    } else {
        Some((1 << (6 - ones)) - 1)
    }
}

/// PSW of the callee: the depth is one more, and counting is on.
fn deeper(mut psw: Psw) -> Result<Psw, Trap> {
    if psw.cde()
        && let Some(mask) = count_mask(psw.cdc())
    {
        if psw.cdc() & mask == mask {
            return Err(TRAP_CDO);
        }
        psw.set_cdc(psw.cdc() + 1);
    }
    psw.set_cde(true);
    Ok(psw)
}

/// Without a count, in call trace mode, there is nothing that can underflow.
fn check_return_depth(psw: Psw) -> Result<(), Trap> {
    match count_mask(psw.cdc()) {
        Some(mask) if psw.cde() && mask != 0 && psw.cdc() & mask == 0 => Err(TRAP_CDU),
        _ => Ok(()),
    }
}

fn check_nesting(psw: Psw) -> Result<(), Trap> {
    match count_mask(psw.cdc()) {
        Some(mask) if psw.cde() && psw.cdc() & mask != 0 => Err(TRAP_NEST),
        _ => Ok(()),
    }
}

/// CALL, CALLA and CALLI. Returns the address where execution continues, which is the trap
/// vector if the call used up the free list.
///
/// The saved PSW has CDE set. Its count is still that of the caller, although the manual
/// increments the count before it writes the area: RET restores the saved PSW as a whole, so an
/// incremented count would grow with every call that returns.
/// Reference: TC1.6.2 architecture manual volume 2, pages 3-63 to 3-66 and 3-317
pub(crate) fn call<E: Env + ?Sized>(
    target: u32,
    return_pc: u32,
    regs: &mut Regs,
    env: &mut E,
) -> Result<u32, Trap> {
    if regs.fcx & LINK == 0 {
        return Err(TRAP_FCU);
    }
    let (caller, callee) = (regs.psw, deeper(regs.psw)?);
    regs.psw.set_cde(true);
    let saved = save(Kind::Upper, regs, env);
    regs.psw = if saved.is_ok() { callee } else { caller };
    let free = saved?;
    regs.a[LINK_REGISTER] = return_pc;
    Ok(finish_save(free, target, regs, env))
}

/// RET. Returns the return address.
pub(crate) fn ret<E: Env + ?Sized>(regs: &mut Regs, env: &mut E) -> Result<u32, Trap> {
    check_return_depth(regs.psw)?;
    let (target, rounding) = (regs.a[LINK_REGISTER] & !1, regs.psw.0 & PSW_RM);
    restore(Kind::Upper, regs, env)?;
    if regs.compat & COMPAT_RM == 0 {
        regs.psw.0 = regs.psw.0 & !PSW_RM | rounding;
    }
    Ok(target)
}

/// RFE. Returns the return address.
pub(crate) fn rfe<E: Env + ?Sized>(regs: &mut Regs, env: &mut E) -> Result<u32, Trap> {
    check_previous(Kind::Upper, regs)?;
    check_nesting(regs.psw)?;
    let (target, pcxi) = (regs.a[LINK_REGISTER] & !1, regs.pcxi);
    restore(Kind::Upper, regs, env)?;
    restore_icr(pcxi, regs);
    Ok(target)
}

/// RFM with debug mode enabled. The debug context at DCX has only four words and is not part
/// of the lists. Returns the return address.
pub(crate) fn rfm<E: Env + ?Sized>(dcx: u32, regs: &mut Regs, env: &mut E) -> Result<u32, Trap> {
    let base = dcx & !0x3F;
    let pcxi = env.read_context(base)?;
    let psw = env.read_context(base + 4)?;
    let stack = env.read_context(base + 8)?;
    let link = env.read_context(base + 12)?;
    let target = regs.a[LINK_REGISTER] & !1;
    restore_icr(regs.pcxi, regs);
    regs.pcxi = pcxi;
    regs.psw = Psw(psw);
    regs.a[STACK] = stack;
    regs.a[LINK_REGISTER] = link;
    Ok(target)
}

fn restore_icr(pcxi: u32, regs: &mut Regs) {
    regs.icr.set_ie(Pcxi(pcxi).pie());
    regs.icr.set_ccpn(Pcxi(pcxi).pcpn());
}

/// Continues at `resume`, or takes the FCD trap with that return address.
///
/// The trap is entered here and not reported as `Err`, because the operation that saved the
/// context has completed, and because its return address is the target of a call or the vector
/// of a handler, which `Trap` cannot express.
pub(crate) fn finish_save<E: Env + ?Sized>(
    free: FreeList,
    resume: u32,
    regs: &mut Regs,
    env: &mut E,
) -> u32 {
    if free == FreeList::Enough {
        return resume;
    }
    regs.syscon |= SYSCON_FCDSF;
    let tin = match save(Kind::Upper, regs, env) {
        // LCX is not checked again: a handler entry for FCD does not raise another FCD.
        Ok(_) => FCD,
        Err(_) => FCU,
    };
    start_trap(TrapClass::Context, tin, resume, regs)
}

/// State in which every handler starts, apart from the return address and the vector.
fn start_handler(return_pc: u32, safe_task: bool, regs: &mut Regs) {
    if !regs.psw.is() {
        regs.a[STACK] = regs.isp;
    }
    regs.psw.set_is(true);
    regs.psw.set_io(SUPERVISOR);
    regs.psw.set_prs(0);
    regs.psw.set_gw(false);
    regs.psw.set_cdc(0);
    regs.psw.set_cde(true);
    regs.psw.0 = regs.psw.0 & !PSW_S | if safe_task { PSW_S } else { 0 };
    regs.icr.set_ie(false);
    regs.a[LINK_REGISTER] = return_pc;
}

fn start_trap(class: TrapClass, tin: u8, return_pc: u32, regs: &mut Regs) -> u32 {
    start_handler(return_pc, regs.syscon & SYSCON_TS != 0, regs);
    regs.d[15] = u32::from(tin);
    regs.btv & !1 | (class as u32) << 5
}

/// Enters a trap handler: saves the upper context, then sets A11, D15, PSW, ICR and PC. An
/// error is a context trap met on the way, such as FCU; then no register has changed.
///
/// FCU itself is entered without a save, because there is no usable save area. It always
/// succeeds, and the handler cannot return.
pub fn enter_trap<E: Env + ?Sized>(
    class: TrapClass,
    tin: u8,
    return_pc: u32,
    regs: &mut Regs,
    env: &mut E,
) -> Result<(), Trap> {
    let free = if (class, tin) == (TrapClass::Context, FCU) {
        FreeList::Enough
    } else {
        save(Kind::Upper, regs, env)?
    };
    let vector = start_trap(class, tin, return_pc, regs);
    regs.pc = finish_save(free, vector, regs, env);
    Ok(())
}

/// Enters the handler of an interrupt with the given priority. An error is a context trap met
/// on the way; then no register has changed.
pub fn enter_interrupt<E: Env + ?Sized>(
    priority: u8,
    return_pc: u32,
    regs: &mut Regs,
    env: &mut E,
) -> Result<(), Trap> {
    let free = save(Kind::Upper, regs, env)?;
    start_handler(return_pc, regs.syscon & SYSCON_IS != 0, regs);
    regs.icr.set_ccpn(u32::from(priority));
    // BIV.VSS selects vectors of 8 bytes instead of 32.
    let shift = if regs.biv & 1 != 0 { 3 } else { 5 };
    let vector = regs.biv & !1 | u32::from(priority) << shift;
    regs.pc = finish_save(free, vector, regs, env);
    Ok(())
}
