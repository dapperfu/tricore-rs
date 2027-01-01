use serde::{Deserialize, Serialize};

/// How the product enters the accumulator.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Acc {
    /// MUL: no accumulator.
    Load,
    Add,
    Sub,
    /// MADDSU: the upper product is added and the lower one subtracted.
    AddSub,
    /// MSUBAD: the upper product is subtracted and the lower one added.
    SubAdd,
}

/// Second factor of an integer operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Source {
    Register,
    Immediate,
    /// The 16-bit form, whose first factor is also the destination.
    Short,
}

/// Part of a register that a Q format operation multiplies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Part {
    Word,
    Lower,
    Upper,
}

/// Halfword selection of the packed operations. The first letter names the half of `b` in the
/// upper product and the second one the half in the lower product. The halves of `a` are the
/// upper and the lower one in this order, except for UU, which exchanges them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Halves {
    Ul,
    Lu,
    Ll,
    Uu,
}

/// What a packed operation does with its two products.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Form {
    /// Two word results in an extended register.
    Words,
    /// Both products combined into one 64-bit value, aligned to bit 16.
    Merged,
    /// Two rounded halfword results. The accumulator is two halfwords.
    Rounded,
    /// As `Rounded`, with two accumulator words in an extended register.
    RoundedWide,
}

/// Operations of this group: the variants are combinations of a multiplier, an accumulator
/// and a result stage.
///
/// Operands: `a` and `b` are the factors, `d` is the accumulator, `c` is the destination, `n`
/// is the left shift of the product and `imm` replaces `b` when the source is immediate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op {
    Integer {
        acc: Acc,
        source: Source,
        signed: bool,
        wide: bool,
        saturate: bool,
    },
    /// The `.Q` operations.
    Fraction {
        acc: Acc,
        parts: (Part, Part),
        wide: bool,
        round: bool,
        saturate: bool,
    },
    /// The `.H` operations.
    Packed {
        acc: Acc,
        halves: Halves,
        form: Form,
        saturate: bool,
    },
}

impl Op {
    pub(crate) const fn acc(self) -> Acc {
        match self {
            Op::Integer { acc, .. } | Op::Fraction { acc, .. } | Op::Packed { acc, .. } => acc,
        }
    }

    /// Whether the destination is an extended register.
    pub(crate) const fn wide_result(self) -> bool {
        match self {
            Op::Integer { wide, .. } | Op::Fraction { wide, .. } => wide,
            Op::Packed { form, .. } => matches!(form, Form::Words | Form::Merged),
        }
    }

    /// Whether the accumulator operand is an extended register.
    pub(crate) const fn wide_accumulator(self) -> bool {
        let wide = match self {
            Op::Packed { form, .. } => !matches!(form, Form::Rounded),
            _ => self.wide_result(),
        };
        wide && !matches!(self.acc(), Acc::Load)
    }
}
