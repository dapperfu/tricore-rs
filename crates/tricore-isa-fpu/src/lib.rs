//! Single precision floating point of TC1.6.2.
//!
//! Capability: all instructions of the group are modeled with integer arithmetic only, so
//! results do not depend on the host. Encodings and syntax are checked against an assembler and
//! a disassembler. The behavior follows the instruction pages of volume 2 of the TC1.6.2
//! architecture manual, 3-403 to 3-427. QSEED.F is within the promised accuracy but not bit
//! exact. Double precision belongs to TC1.8 and is not decoded.
//!
//! Some flag formulas on those pages disagree with IEEE 754, which the manual claims, or with
//! each other. The FPU chapter of volume 1, which is not available, has to settle them. Until
//! then:
//! - An exact result of zero raises no FU. The formulas only ask for less than 2^-126.
//! - Infinity minus infinity raises FI in ADD.F and SUB.F, as the pages of MADD.F and MSUB.F say.
//!   The formulas of ADD.F and SUB.F have only the signaling NaN.
//! - 0/0 and NaN/0 raise no FZ. The formula of DIV.F excludes only an infinite dividend.
//! - A denormal operand of FTOI, FTOU and their versions counts as zero and is exact, because
//!   page 3-405 names CMP.F as the only exception. The formulas do not replace it.
//! - A tiny result of Q31TOF becomes zero, as in the arithmetic instructions.
//!
//! FPU traps are the core's, because FPU_TRAP_CON is a CSFR. The sticky bits in the PSW do not
//! tell which exceptions the last instruction raised, so [`raised`] reports them.
#![forbid(unsafe_code)]

mod convert;
mod encoding;
mod exact;
mod single;
mod status;

pub use encoding::{Op, decode, disassemble};
pub use status::{FI, FU, FV, FX, FZ};

use exact::Outcome;
use single::Single;
use status::Rounding;
use tricore_base::{Env, Flow, Operands, Regs, Trap};

fn data(regs: &Regs, n: u8) -> u32 {
    regs.d[usize::from(n & 15)]
}

/// Result and exceptions of an operation. `None` for UPDFL, which has neither.
fn evaluate(op: Op, o: &Operands, regs: &Regs) -> Option<Outcome> {
    let (a, b) = (data(regs, o.a), data(regs, o.b));
    let (x, y, acc) = (Single(a), Single(b), Single(data(regs, o.d)));
    let rm = status::rounding(regs.psw);
    Some(match op {
        Op::AddF => single::add(acc, x, false, rm),
        Op::SubF => single::add(acc, x, true, rm),
        Op::MulF => single::mul(x, y, rm),
        Op::DivF => single::div(x, y, rm),
        Op::MaddF => single::fused(acc, x, y, false, rm),
        Op::MsubF => single::fused(acc, x, y, true, rm),
        Op::CmpF => single::compare(x, y),
        Op::QseedF => single::reciprocal_root_seed(x),
        Op::Itof => convert::from_signed(a, rm),
        Op::Utof => convert::from_unsigned(a, rm),
        Op::Q31tof => convert::from_q31(a, b, rm),
        Op::Ftoi => convert::to_signed(x, rm),
        Op::Ftoiz => convert::truncated(convert::to_signed(x, Rounding::Zero)),
        Op::Ftou => convert::to_unsigned(x, rm),
        Op::Ftouz => convert::truncated(convert::to_unsigned(x, Rounding::Zero)),
        Op::Ftoq31 => convert::to_q31(x, b, rm),
        Op::Ftoq31z => convert::truncated(convert::to_q31(x, b, Rounding::Zero)),
        Op::Ftohp => convert::to_half(x, rm),
        Op::Hptof => convert::from_half(a),
        Op::Updfl => return None,
    })
}

/// Purpose: Tell the core which exceptions an instruction raises, for its FPU trap control.
/// Rationale: The flags in the PSW are sticky, so they cannot answer this after the fact.
/// Constraints: Call it with the registers before `execute`, which may overwrite an operand.
/// The result is a set of [`FI`], [`FV`], [`FZ`], [`FU`] and [`FX`] at their positions in the
/// PSW, which are also the positions of the captured flags in FPU_TRAP_CON. An enable bit of
/// FPU_TRAP_CON is 8 positions below its flag. UPDFL raises nothing.
/// Requirements: None
/// Plans: 71@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD TC3xx, Infra/Sfr/TC37x/IfxCpu_regdef.h, Ifx_CPU_FPU_TRAP_CON_Bits
pub fn raised(op: Op, o: &Operands, regs: &Regs) -> u32 {
    evaluate(op, o, regs).map_or(0, |outcome| outcome.raised)
}

/// Purpose: Execute one operation of the group. `len` is the instruction length in bytes.
/// Rationale: Every operation goes through the same integer arithmetic and one rounding step, so
/// a run gives the same bits on every host.
/// Assumptions: Denormal operands count as zero and tiny results become zero, except where a
/// module says otherwise.
/// Requirements: None
/// Plans: 71@plans/20270101_013114_tricore-emulator-parallel-build.md
pub fn execute<E: Env + ?Sized>(
    op: Op,
    o: &Operands,
    _len: u32,
    regs: &mut Regs,
    _env: &mut E,
) -> Result<Flow, Trap> {
    match evaluate(op, o, regs) {
        Some(Outcome { value, raised }) => {
            regs.d[usize::from(o.c & 15)] = value;
            status::record(&mut regs.psw, raised);
        }
        None => {
            let fields = data(regs, o.a);
            status::update(&mut regs.psw, fields);
        }
    }
    Ok(Flow::Next)
}
