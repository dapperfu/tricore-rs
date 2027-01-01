use serde::{Deserialize, Serialize};

/// Data type of a load or store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Data {
    B,
    Bu,
    H,
    Hu,
    W,
    /// Data register pair.
    D,
    /// Address register.
    A,
    /// Address register pair.
    Da,
    /// Half word in the upper half of a data register.
    Q,
}

/// Addressing mode. The base register is operand `b`, the offset or step is `imm`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mode {
    /// The address is `imm`.
    Absolute,
    /// Base plus 10-bit offset. It differs from `Base` only in the assembler text.
    Short,
    /// Base plus 16-bit offset, or the scaled offset of a 16-bit format.
    Base,
    /// Base without an offset field.
    Register,
    PostIncrement,
    /// Post-increment by the data size, without an offset field. `imm` holds the size.
    PostStep,
    PreIncrement,
    Circular,
    BitReverse,
    /// `[P+i]` of SWAP.W and SWAPMSK.W.
    Index,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Atomic {
    SwapW,
    SwapmskW,
    CmpswapW,
    Ldmst,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cache {
    AddressW,
    AddressWi,
    AddressI,
    IndexW,
    IndexWi,
    IndexI,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Context {
    Ldlcx,
    Lducx,
    Stlcx,
    Stucx,
}

/// Operations of this group, independent of the instruction format.
///
/// Memory operations use `a` as the data register and `b` as the base register. Register
/// operations use `a`, `b` as sources and `c` as the destination.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op {
    Load(Data, Mode),
    Store(Data, Mode),
    /// ST.T: bit `pos` of the byte at `imm` becomes `n`.
    StoreBit,
    Atomic(Atomic, Mode),
    Cache(Cache, Mode),
    Context(Context, Mode),
    Lea(Mode),
    Lha,
    MovA,
    MovAConst,
    MovAa,
    MovD,
    MovhA,
    AddA,
    /// Two-operand 16-bit form, where `a` is the destination too.
    AddATwo,
    AddAConst,
    SubA,
    /// 16-bit form, which subtracts from the stack pointer.
    SubSp,
    AddihA,
    AddscA,
    AddscAt,
    EqA,
    NeA,
    LtA,
    GeA,
    EqzA,
    NezA,
}
