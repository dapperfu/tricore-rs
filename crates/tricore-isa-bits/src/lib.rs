//! Shifts, bit fields, bit logic, division and packing.
//!
//! Purpose: TC1.6.2 instruction group for everything that moves, tests or divides bits.
//! Rationale: Decoding gives an operation with its operand sources, so one implementation
//! serves all formats of an instruction.
//! Constraints: Some results are undefined in the manual. A bit field that leaves the word and
//! EXTR of width 0 are unsupported. EXTR.U of width 0 gives 0, DEXTR takes the low 5 bits of a
//! position above 31, and DVADJ calculates on after a division that did overflow.
//! Requirements: None
//! Plans: 67@plans/20270101_013114_tricore-emulator-parallel-build.md
//! Plans: 37@plans/20270101_023010_examples-gcc-socketcan-dbc.md
//! Reference: TC1.6.2 architecture manual, volume 2 (2020-01-15), section 3.1, pages by name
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
