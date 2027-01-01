//! Execution.
use crate::context::{self, Kind};
use crate::{Cond, Op};
use tricore_base::{Env, Flow, Operands, Regs, Trap, TrapClass, sext};
use tricore_memory::Width;

const DBGSR: u16 = 0xFD00;
const DCX: u16 = 0xFD44;
const DBGTCR: u16 = 0xFD48;
/// DBGSR.DE, debug mode enabled.
const DEBUG_ENABLED: u32 = 1;
/// SYSCON.U1_IED takes the interrupt instructions away from user 1.
const SYSCON_U1_IED: u32 = 1 << 16;
const SUPERVISOR: u32 = 2;
const USER_0: u32 = 0;
const STACK: usize = 10;
const LINK_REGISTER: usize = 11;

fn require_supervisor(regs: &Regs) -> Result<(), Trap> {
    if regs.psw.io() == SUPERVISOR {
        Ok(())
    } else {
        Err(Trap::PRIV)
    }
}

/// ENABLE, DISABLE and RESTORE are also open to user 1, unless SYSCON forbids it.
fn require_interrupt_control(regs: &Regs) -> Result<(), Trap> {
    match regs.psw.io() {
        SUPERVISOR => Ok(()),
        USER_0 => Err(Trap::PRIV),
        _ if regs.syscon & SYSCON_U1_IED != 0 => Err(Trap::PRIV),
        _ => Ok(()),
    }
}

/// The counter of LOOP can be a global address register, which needs PSW.GW like any other write.
fn require_global_write(regs: &Regs, register: usize) -> Result<(), Trap> {
    if matches!(register, 0 | 1 | 8 | 9) && !regs.psw.gw() {
        return Err(Trap::GRWP);
    }
    Ok(())
}

fn holds(c: Cond, x: u32, y: u32) -> bool {
    match c {
        Cond::Eq => x == y,
        Cond::Ne | Cond::NeInc | Cond::NeDec => x != y,
        Cond::Ge => x as i32 >= y as i32,
        Cond::GeU => x >= y,
        Cond::Lt => (x as i32) < y as i32,
        Cond::LtU => x < y,
    }
}

/// FCALL: only the return address goes to the stack, and no context is saved.
fn fast_call<E: Env + ?Sized>(
    target: u32,
    return_pc: u32,
    regs: &mut Regs,
    env: &mut E,
) -> Result<Flow, Trap> {
    let stack = regs.a[STACK].wrapping_sub(4);
    env.write(regs, stack, Width::Word, regs.a[LINK_REGISTER].into())?;
    regs.a[STACK] = stack;
    regs.a[LINK_REGISTER] = return_pc;
    Ok(Flow::Jump(target))
}

fn fast_return<E: Env + ?Sized>(regs: &mut Regs, env: &mut E) -> Result<Flow, Trap> {
    let (target, stack) = (regs.a[LINK_REGISTER] & !1, regs.a[STACK]);
    regs.a[LINK_REGISTER] = env.read(regs, stack, Width::Word)? as u32;
    regs.a[STACK] = stack.wrapping_add(4);
    Ok(Flow::Jump(target))
}

fn link(target: u32, next: u32, regs: &mut Regs) -> Flow {
    regs.a[LINK_REGISTER] = next;
    Flow::Jump(target)
}

/// After a lower context save. Execution goes on in line unless the FCD trap was taken.
fn after_save<E: Env + ?Sized>(
    free: context::FreeList,
    next: u32,
    regs: &mut Regs,
    env: &mut E,
) -> Flow {
    match free {
        context::FreeList::Enough => Flow::Next,
        context::FreeList::Depleted => Flow::Jump(context::finish_save(free, next, regs, env)),
    }
}

/// Reference: TC1.6.2 architecture manual volume 2, page 3-321
fn return_from_monitor<E: Env + ?Sized>(regs: &mut Regs, env: &mut E) -> Result<Flow, Trap> {
    require_supervisor(regs)?;
    if env.read_csfr(regs, DBGSR)? & DEBUG_ENABLED == 0 {
        return Ok(Flow::Next);
    }
    let dcx = env.read_csfr(regs, DCX)?;
    let target = context::rfm(dcx, regs, env)?;
    // The debug trap active bit, DTA, is the only one of this register.
    env.write_csfr(regs, DBGTCR, 0)?;
    Ok(Flow::Jump(target))
}

#[inline(always)]
pub(crate) fn execute<E: Env + ?Sized>(
    op: Op,
    o: &Operands,
    len: u32,
    regs: &mut Regs,
    env: &mut E,
) -> Result<Flow, Trap> {
    let (a, b) = (usize::from(o.a & 15), usize::from(o.b & 15));
    let absolute = o.imm as u32;
    let target = regs.pc.wrapping_add(absolute);
    let next = regs.pc.wrapping_add(len);
    let indirect = regs.a[a] & !1;
    let value = regs.d[a];
    let branch = |taken: bool| {
        Ok(if taken {
            Flow::Jump(target)
        } else {
            Flow::Next
        })
    };
    match op {
        Op::J | Op::Loopu => branch(true),
        Op::Ja => Ok(Flow::Jump(absolute)),
        Op::Ji => Ok(Flow::Jump(indirect)),
        Op::Jl => Ok(link(target, next, regs)),
        Op::Jla => Ok(link(absolute, next, regs)),
        Op::Jli => Ok(link(indirect, next, regs)),

        Op::Jump(c) | Op::JumpConst(c) => {
            let other = match op {
                Op::Jump(_) => regs.d[b],
                _ if c.unsigned() => o.b.into(),
                _ => sext(o.b.into(), 4) as u32,
            };
            match c {
                Cond::NeInc => regs.d[a] = value.wrapping_add(1),
                Cond::NeDec => regs.d[a] = value.wrapping_sub(1),
                _ => {}
            }
            branch(holds(c, value, other))
        }
        Op::JzD => branch(value == 0),
        Op::JnzD => branch(value != 0),
        Op::Jgez => branch(value as i32 >= 0),
        Op::Jgtz => branch(value as i32 > 0),
        Op::Jlez => branch(value as i32 <= 0),
        Op::Jltz => branch((value as i32) < 0),
        Op::JzT => branch(value >> (o.pos & 31) & 1 == 0),
        Op::JnzT => branch(value >> (o.pos & 31) & 1 != 0),
        Op::JeqA => branch(regs.a[a] == regs.a[b]),
        Op::JneA => branch(regs.a[a] != regs.a[b]),
        Op::JzA => branch(regs.a[a] == 0),
        Op::JnzA => branch(regs.a[a] != 0),
        Op::Loop => {
            require_global_write(regs, a)?;
            let count = regs.a[a];
            regs.a[a] = count.wrapping_sub(1);
            branch(count != 0)
        }

        Op::Call => context::call(target, next, regs, env).map(Flow::Jump),
        Op::Calla => context::call(absolute, next, regs, env).map(Flow::Jump),
        Op::Calli => context::call(indirect, next, regs, env).map(Flow::Jump),
        Op::Fcall => fast_call(target, next, regs, env),
        Op::Fcalla => fast_call(absolute, next, regs, env),
        Op::Fcalli => fast_call(indirect, next, regs, env),
        Op::Ret => context::ret(regs, env).map(Flow::Jump),
        Op::Fret => fast_return(regs, env),
        Op::Rfe => context::rfe(regs, env).map(Flow::Jump),
        Op::Rfm => return_from_monitor(regs, env),

        Op::Bisr => {
            require_supervisor(regs)?;
            let free = context::save(Kind::Lower, regs, env)?;
            regs.icr.set_ie(true);
            regs.icr.set_ccpn(absolute);
            Ok(after_save(free, next, regs, env))
        }
        Op::Svlcx => {
            let free = context::save(Kind::Lower, regs, env)?;
            Ok(after_save(free, next, regs, env))
        }
        Op::Rslcx => context::restore(Kind::Lower, regs, env).map(|()| Flow::Next),

        Op::Syscall => Err(Trap::after(TrapClass::SystemCall, absolute as u8)),
        Op::Trapv if regs.psw.v() => Err(Trap::new(TrapClass::Assertion, 1)),
        Op::Trapsv if regs.psw.sv() => Err(Trap::new(TrapClass::Assertion, 2)),
        // The core completes every instruction before the next, so a barrier has no work.
        Op::Nop | Op::Isync | Op::Dsync | Op::Trapv | Op::Trapsv => Ok(Flow::Next),
        Op::Debug => {
            let on = env.read_csfr(regs, DBGSR)? & DEBUG_ENABLED != 0;
            Ok(if on { Flow::Debug } else { Flow::Next })
        }
        Op::Wait => Ok(Flow::Wait),

        Op::Enable | Op::Disable | Op::DisableD | Op::Restore => {
            require_interrupt_control(regs)?;
            if op == Op::DisableD {
                regs.d[a] = regs.icr.ie().into();
            }
            regs.icr
                .set_ie(op == Op::Enable || op == Op::Restore && value & 1 != 0);
            Ok(Flow::Next)
        }
        Op::Mfcr => {
            regs.d[usize::from(o.c & 15)] = env.read_csfr(regs, absolute as u16)?;
            Ok(Flow::Next)
        }
        Op::Mtcr => {
            require_supervisor(regs)?;
            env.write_csfr(regs, absolute as u16, value)?;
            Ok(Flow::Next)
        }
        Op::Rstv => {
            regs.psw.set_v(false);
            regs.psw.set_sv(false);
            regs.psw.set_av(false);
            regs.psw.set_sav(false);
            Ok(Flow::Next)
        }
    }
}
