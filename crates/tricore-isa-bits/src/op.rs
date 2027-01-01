use serde::{Deserialize, Serialize};

/// Where a shift count comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Count {
    /// D[b].
    Reg,
    /// `imm`.
    Const,
    /// `imm` of the 16-bit format, where D[a] is source and destination.
    Short,
}

/// Where a value to insert comes from: D[b] or `imm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Value {
    Reg,
    Const,
}

/// Where the position and the width of a bit field come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Field {
    /// `pos` and `width`.
    Const,
    /// D[d] and `width`.
    RegPos,
    /// The low and the high word of E[d].
    Pair,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Shift {
    Logical,
    Arithmetic,
    Saturating,
    LogicalHalves,
    ArithmeticHalves,
}

/// Logic function of two bits. `AndNot` and `OrNot` invert the second one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Gate {
    And,
    Or,
    Nor,
    AndNot,
    Nand,
    OrNot,
    Xnor,
    Xor,
}

/// What happens to the gate output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Combine {
    /// Replaces D[c].
    Set,
    /// Combines with bit 0 of D[c].
    And,
    Or,
    /// Shifts into D[c] from the right.
    Shift,
}

/// Operations with D[a] as the only source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Unary {
    LeadingZeros,
    LeadingOnes,
    LeadingSigns,
    LeadingZerosHalves,
    LeadingOnesHalves,
    LeadingSignsHalves,
    Parity,
    Popcount,
    /// The result is E[c].
    Split,
    /// The result is E[c].
    Unpack,
}

/// Data of a CRC-32 instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Crc {
    Byte,
    /// Most significant byte first.
    WordBig,
    /// Least significant byte first.
    WordLittle,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DivInit {
    Word,
    WordUnsigned,
    Byte,
    ByteUnsigned,
    Half,
    HalfUnsigned,
}

/// Operations of this group. The parameters select the operand sources.
///
/// Registers in `Operands` are the instruction fields. Fields that an operation does not name
/// here keep the raw bits of the instruction. Results go to D[c], or to E[c] where noted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op {
    /// D[a] by a count.
    Shift(Shift, Count),
    /// D[a] by the control value `imm`.
    Shuffle,
    /// Field of D[a].
    Extract {
        signed: bool,
        field: Field,
    },
    /// Value into a field of D[a].
    Insert(Value, Field),
    /// Result in E[c].
    Imask(Value, Field),
    /// D[a]:D[b] from `pos`, or from D[d] with `Field::RegPos`.
    ExtractDouble(Field),
    /// D[a] bit `pos` and D[b] bit `n`.
    Bit(Combine, Gate),
    /// D[a] with bit `pos` from D[b] bit `n`.
    InsertBit {
        invert: bool,
    },
    Unary(Unary),
    /// D[a] and D[b].
    Merge,
    /// Seed D[b] and data D[a].
    Crc32(Crc),
    /// Seed D[d], parameters D[a] and data D[b].
    CrcN,
    /// D[a] by D[b] to E[c].
    DivInit(DivInit),
    /// E[d] by D[b] to E[c].
    DivStep {
        signed: bool,
    },
    /// E[d] by D[b] to E[c].
    DivAdjust,
    /// D[a] by D[b] to E[c].
    Divide {
        signed: bool,
    },
    /// E[d] and the sign of D[a].
    Pack,
}
