//! FPU view of the user status bits, PSW[31:24].
//!
//! FS (31) tells whether the last FPU instruction raised anything. FI, FV, FZ, FU and FX
//! (30 to 26) are sticky. The positions of the exception bits agree with the captured bits of
//! FPU_TRAP_CON in `Ifx*Cpu_regdef.h` of iLLD.
//!
//! Reference: TC1.6.2 architecture manual volume 2, the flag tables of chapter 3.2 for FS and the
//! sticky rule, page 3-426 for UPDFL and the position of RM with 01 as up, page 3-408 for 11 as
//! toward zero. 00 as nearest and 10 as down are not in this volume.

use tricore_base::Psw;

/// Some exception, by the last FPU instruction only.
const FS: u32 = 1 << 31;
/// Invalid operation.
pub const FI: u32 = 1 << 30;
/// Overflow.
pub const FV: u32 = 1 << 29;
/// Division by zero.
pub const FZ: u32 = 1 << 28;
/// Underflow.
pub const FU: u32 = 1 << 27;
/// Inexact.
pub const FX: u32 = 1 << 26;

/// Rounding mode, PSW.RM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    Nearest,
    Up,
    Down,
    Zero,
}

pub(crate) fn rounding(psw: Psw) -> Rounding {
    match psw.0 >> 24 & 3 {
        0 => Rounding::Nearest,
        1 => Rounding::Up,
        2 => Rounding::Down,
        _ => Rounding::Zero,
    }
}

/// Records the exceptions of one instruction.
pub(crate) fn record(psw: &mut Psw, raised: u32) {
    psw.0 = psw.0 & !FS | raised;
    if raised != 0 {
        psw.0 |= FS;
    }
}

/// UPDFL: `fields[15:8]` selects the bits of PSW[31:24] that take their value from `fields[7:0]`.
pub(crate) fn update(psw: &mut Psw, fields: u32) {
    let mask = (fields >> 8 & 0xFF) << 24;
    psw.0 = psw.0 & !mask | fields << 24 & mask;
}
