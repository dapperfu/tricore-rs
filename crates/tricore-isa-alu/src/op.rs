use serde::{Deserialize, Serialize};

/// Operations of this group. A 16-bit and a 32-bit instruction with the same effect share their
/// kind and differ only in the form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Op {
    pub kind: Kind,
    pub form: Form,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// Arithmetic per lane that sets V, SV, AV and SAV.
    Arith(Arith, Lane, Range),
    /// ADDX, ADDC, SUBX, SUBC: as the word arithmetic, and C.
    Carry {
        subtract: bool,
        carry_in: bool,
    },
    Logic(Logic),
    /// A comparison of words, combined with the old value of the destination.
    Compare(Combine, Cond),
    /// EQ.B and the like: every lane of the result is all ones or all zeros.
    CompareLanes(Cond, Lane),
    EqAny(Lane),
    Extreme(Extreme, Lane),
    /// IXMAX and IXMIN: search step over two halfwords with an index.
    Indexed(Extreme),
    /// CADD, CADDN, CSUB, CSUBN. Without the condition, the result is the first source and the
    /// flags do not change.
    Conditional {
        arith: Arith,
        when: bool,
    },
    /// SEL, SELN: the first source with the condition, the second without it.
    Select {
        when: bool,
    },
    /// CMOV, CMOVN: the second source with the condition, otherwise no change.
    ConditionalMove {
        when: bool,
    },
    Saturate(Lane, Range),
    Mov,
    /// MOV E[c], with one source that is sign-extended to 64 bits.
    MovExtended,
    /// MOV E[c], D[a], D[b].
    MovPair,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Arith {
    Add,
    Sub,
    /// Second source minus first source.
    Rsub,
    AbsDif,
    /// Absolute value of the second source.
    Abs,
}

/// Lane size in bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Lane {
    B = 8,
    H = 16,
    W = 32,
}

/// How a result outside the lane is handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Range {
    Wrap,
    Signed,
    Unsigned,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Logic {
    And,
    Nand,
    Or,
    Nor,
    Xor,
    Xnor,
    Andn,
    Orn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cond {
    Eq,
    Ne,
    Lt,
    LtU,
    Ge,
    GeU,
}

/// What a comparison does with the old value of the destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Combine {
    Replace,
    /// AND, OR, XOR into bit 0. The other bits stay.
    And,
    Or,
    Xor,
    /// The old value moves left by one and the comparison becomes bit 0.
    Shift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Extreme {
    Min,
    MinU,
    Max,
    MaxU,
}

/// Operands in assembler order. `C`, `A`, `B`, `D` are the fields of `Operands`, `E` is a
/// register pair. A destination that is also a source appears once in the 16-bit forms, and the
/// decoder then sets `a` to `c`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Form {
    C,
    CA,
    CB,
    CAB,
    CDB,
    CDAB,
    EcB,
    EcAB,
    EcEdB,
    CImm,
    /// A 16-bit constant that is zero-extended: MOV.U.
    CImmU,
    /// A 16-bit constant for the upper halfword: MOVH.
    CHigh,
    CAImm,
    /// A 16-bit constant: ADDI.
    CAImm16,
    /// A 16-bit constant for the upper halfword: ADDIH.
    CAHigh,
    CDImm,
    CDAImm,
    EcImm,
}

impl Form {
    /// Whether the second source is `imm` and not `b`.
    pub const fn immediate(self) -> bool {
        matches!(
            self,
            Form::C
                | Form::CImm
                | Form::CImmU
                | Form::CHigh
                | Form::CAImm
                | Form::CAImm16
                | Form::CAHigh
                | Form::CDImm
                | Form::CDAImm
                | Form::EcImm
        )
    }
}
