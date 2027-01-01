//! Shifts, bit fields, bit logic, division and packing.
//!
//! Purpose: TC1.6.2 instruction group for everything that moves, tests or divides bits.
//! Rationale: Decoding gives an operation with its operand sources, so one implementation
//! serves all formats of an instruction.
//! Constraints: The architecture manual, volume 2, is not available locally. Semantics, status
//! flags and undefined cases are from knowledge of the architecture, not from a local source.
//! Local sources confirm only the low 5 bits of the DEXTR position, the results of CRC32B.W
//! (checksums of boot mode headers) and the parameter word of CRCN.
//! Requirements: None
//! Plans: 67@plans/20270101_013114_tricore-emulator-parallel-build.md
//! Reference: reference/llvm-tricore/lib/Target/TriCore/TriCoreInstrFormats.td, formats
//! Reference: reference/llvm-tricore/lib/Target/TriCore/TriCoreInstrInfo.td, operation codes
//! Reference: iLLD TC4xx 2.5.0, IfxCpu_IntrinsicsGnuc.h, Ifx__ror, Ifx__calculateCrcN
#![forbid(unsafe_code)]

mod crc;
mod decode;
mod divide;
mod execute;
mod field;
mod float;
mod op;
mod scan;
mod shift;
mod text;

pub use decode::decode;
pub use execute::execute;
pub use op::{Combine, Count, Crc, DivInit, Field, Gate, Op, Shift, Unary, Value};
pub use text::disassemble;
