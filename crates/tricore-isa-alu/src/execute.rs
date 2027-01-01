use crate::math::{self, Outcome};
use crate::op::{Combine, Kind, Lane, Op, Range};
use tricore_base::{Env, Flow, Operands, Regs, Trap};

/// Executes one operation. `len` is the instruction length in bytes.
///
/// Purpose: Execution of the register and immediate arithmetic group.
/// Rationale: The kinds describe what varies (lanes, saturation, condition), so one rule for the
/// flags serves every size.
/// Assumptions: The TriCore architecture manual, volume 2, is not available locally. Semantics
/// and flags come from knowledge of that manual and are not checked against a chip. As it
/// defines them, V and AV of a saturating operation come from the result before saturation.
/// Requirements: None
/// Plans: 66@plans/20270101_013114_tricore-emulator-parallel-build.md
pub fn execute<E: Env + ?Sized>(
    op: Op,
    o: &Operands,
    _len: u32,
    regs: &mut Regs,
    _env: &mut E,
) -> Result<Flow, Trap> {
    let d = |n: u8| regs.d[usize::from(n & 15)];
    let a = d(o.a);
    let b = if op.form.immediate() {
        o.imm as u32
    } else {
        d(o.b)
    };
    let result = match op.kind {
        Kind::Arith(arith, lane, range) => {
            let out = math::arith(arith, lane, range, a, b);
            finish(regs, out)
        }
        Kind::Carry { subtract, carry_in } => {
            let carry = if carry_in { regs.psw.c() } else { subtract };
            let (out, carry) = math::add_with_carry(a, b, subtract, carry);
            regs.psw.set_c(carry);
            finish(regs, out)
        }
        Kind::Logic(logic) => math::logic(logic, a, b),
        Kind::Compare(combine, cond) => {
            let (old, hit) = (d(o.c), u32::from(math::compare(cond, Lane::W, a, b)));
            match combine {
                Combine::Replace => hit,
                Combine::And => old & (hit | !1),
                Combine::Or => old | hit,
                Combine::Xor => old ^ hit,
                Combine::Shift => old << 1 | hit,
            }
        }
        Kind::CompareLanes(cond, lane) => math::compare_lanes(cond, lane, a, b),
        Kind::EqAny(lane) => u32::from(math::any_equal(lane, a, b)),
        Kind::Extreme(extreme, lane) => math::extreme(extreme, lane, a, b),
        Kind::Conditional { arith, when } => {
            if (d(o.d) != 0) == when {
                finish(regs, math::arith(arith, Lane::W, Range::Wrap, a, b))
            } else {
                a
            }
        }
        Kind::Select { when } => {
            if (d(o.d) != 0) == when {
                a
            } else {
                b
            }
        }
        Kind::ConditionalMove { when } => {
            if (d(o.d) != 0) == when {
                b
            } else {
                a
            }
        }
        Kind::Saturate(lane, range) => math::saturate(lane, range, a),
        Kind::Mov => b,
        Kind::MovExtended => return set_pair(regs, o.c, i64::from(b as i32) as u64),
        Kind::MovPair => return set_pair(regs, o.c, u64::from(a) << 32 | u64::from(b)),
        Kind::Indexed(extreme) => {
            if o.d & 1 != 0 {
                return Err(Trap::OPD);
            }
            let next = math::indexed(extreme, regs.e(o.d), b);
            return set_pair(regs, o.c, next);
        }
    };
    regs.d[usize::from(o.c & 15)] = result;
    Ok(Flow::Next)
}

fn finish(regs: &mut Regs, out: Outcome) -> u32 {
    regs.psw.set_overflow(out.overflow, out.advance);
    out.value
}

fn set_pair(regs: &mut Regs, n: u8, value: u64) -> Result<Flow, Trap> {
    if n & 1 != 0 {
        return Err(Trap::OPD);
    }
    regs.set_e(n, value);
    Ok(Flow::Next)
}
