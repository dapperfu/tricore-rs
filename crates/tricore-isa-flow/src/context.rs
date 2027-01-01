//! Context save areas, and the entry to traps and interrupts.
use tricore_base::{Env, Regs, Trap, TrapClass};

/// Enters a trap handler: saves the upper context, then sets A11, D15, PSW, ICR and PC. An
/// error is a context trap met on the way, such as FCU.
pub fn enter_trap<E: Env + ?Sized>(
    _class: TrapClass,
    _tin: u8,
    _return_pc: u32,
    _regs: &mut Regs,
    _env: &mut E,
) -> Result<(), Trap> {
    Err(Trap::Unsupported("trap entry".into()))
}

/// Enters the handler of an interrupt with the given priority.
pub fn enter_interrupt<E: Env + ?Sized>(
    _priority: u8,
    _return_pc: u32,
    _regs: &mut Regs,
    _env: &mut E,
) -> Result<(), Trap> {
    Err(Trap::Unsupported("interrupt entry".into()))
}
