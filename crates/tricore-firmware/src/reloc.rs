//! Relocation types and formulas of the TriCore EABI.

/// Instruction or data field that receives the value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Word32,
    RelB,
    AbsB,
    Bol,
    Br,
    Rlc,
    Abs,
}

/// How the value follows from symbol plus addend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Formula {
    Absolute,
    PcRelative,
    /// Upper half, adjusted for a sign-extended lower half.
    High,
    Low,
}

/// Purpose: put a symbol address into an instruction or data word.
/// Constraints: small data and PCP relocations are left out, as the firmware uses none.
/// Requirements: None
/// Plans: 83@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: TriCore EABI v2.3, 4.4.1 tables 12 and 4.4.2 table 13
const TYPES: &[(u8, Field, Formula)] = &[
    (1, Field::Word32, Formula::PcRelative),
    (2, Field::Word32, Formula::Absolute),
    (3, Field::RelB, Formula::PcRelative),
    (4, Field::AbsB, Formula::Absolute),
    (6, Field::Rlc, Formula::High),
    (7, Field::Rlc, Formula::Low),
    (8, Field::Bol, Formula::Low),
    (9, Field::Abs, Formula::Absolute),
    (11, Field::Br, Formula::PcRelative),
];

/// R_TRICORE_NONE, and the relaxation hint of the GNU assembler, which changes no bits.
const IGNORED: [u8; 2] = [0, 82];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Kind {
    field: Field,
    formula: Formula,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lookup {
    Apply(Kind),
    Ignore,
    Unknown,
}

pub(crate) fn lookup(number: u8) -> Lookup {
    if IGNORED.contains(&number) {
        return Lookup::Ignore;
    }
    TYPES
        .iter()
        .find(|t| t.0 == number)
        .map_or(Lookup::Unknown, |&(_, field, formula)| {
            Lookup::Apply(Kind { field, formula })
        })
}

impl Kind {
    pub(crate) fn is_pc_relative(self) -> bool {
        self.formula == Formula::PcRelative
    }

    /// The word with its field set, or the value that does not fit.
    pub(crate) fn apply(self, word: u32, target: u32, place: u32) -> Result<u32, u32> {
        let value = match self.formula {
            Formula::Absolute => target,
            Formula::PcRelative => target.wrapping_sub(place),
            Formula::High => target.wrapping_add(0x8000) >> 16,
            Formula::Low => target & 0xFFFF,
        };
        let (mask, bits) = self.field.encode(value).ok_or(value)?;
        Ok(word & !mask | bits)
    }
}

/// Moves `len` bits of `value` from bit `from` to bit `to`.
const fn field(value: u32, from: u32, len: u32, to: u32) -> u32 {
    (value >> from & ((1 << len) - 1)) << to
}

const fn fits_even(value: u32, bits: u32) -> bool {
    let signed = value as i32;
    let limit = 1 << (bits - 1);
    value & 1 == 0 && signed >= -limit && signed < limit
}

impl Field {
    /// Mask of the field and the bits in it, or `None` when the value does not fit.
    fn encode(self, v: u32) -> Option<(u32, u32)> {
        match self {
            Field::Word32 => Some((u32::MAX, v)),
            Field::RelB => {
                fits_even(v, 25).then(|| (0xFFFF_FF00, field(v, 1, 16, 16) | field(v, 17, 8, 8)))
            }
            Field::AbsB => (v & 0x0FE0_0001 == 0).then(|| {
                (
                    0xFFFF_FF00,
                    field(v, 1, 16, 16) | field(v, 17, 4, 8) | field(v, 28, 4, 12),
                )
            }),
            Field::Bol => Some((
                0xFFFF_0000,
                field(v, 0, 6, 16) | field(v, 6, 4, 28) | field(v, 10, 6, 22),
            )),
            Field::Br => fits_even(v, 16).then(|| (0x7FFF_0000, field(v, 1, 15, 16))),
            Field::Rlc => Some((0x0FFF_F000, field(v, 0, 16, 12))),
            Field::Abs => (v & 0x0FFF_C000 == 0).then(|| {
                (
                    0xF3FF_F000,
                    field(v, 0, 6, 16)
                        | field(v, 6, 4, 28)
                        | field(v, 10, 4, 22)
                        | field(v, 28, 4, 12),
                )
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (type, word before, S + A, P, word after). The words after are composed by hand from the
    /// field tables of the EABI.
    const CASES: &[(u8, u32, u32, u32, u32)] = &[
        // .word target - .   0x80001000 - 0x80000010
        (1, 0, 0x8000_1000, 0x8000_0010, 0x0000_0FF0),
        (2, 0xFFFF_FFFF, 0x7000_0123, 0x8000_0000, 0x7000_0123),
        // call +0x1234: disp24 = 0x00091A, low half 0x091A
        (3, 0x0000_006D, 0x8000_1234, 0x8000_0000, 0x091A_006D),
        // call -2: disp24 = 0xFFFFFF
        (3, 0x0000_006D, 0x8000_0FFE, 0x8000_1000, 0xFFFF_FF6D),
        // j +0x300000: disp24 = 0x180000
        (3, 0x0000_001D, 0x8030_0000, 0x8000_0000, 0x0000_181D),
        // calla 0x801E2468: RV[16:1] = 0x1234, RV[20:17] = 0xF, RV[31:28] = 8
        (4, 0x0000_00ED, 0x801E_2468, 0, 0x1234_8FED),
        // movh.a %a2,hi:0x70008000: the lower half is negative, so 0x7001
        (6, 0x2000_0091, 0x7000_8000, 0, 0x2700_1091),
        (6, 0x2000_0091, 0x7000_7FFF, 0, 0x2700_0091),
        // addi %d2,%d2,lo:0x70008000
        (7, 0x2000_021B, 0x7000_8000, 0, 0x2800_021B),
        // lea %a2,[%a2]lo:0x8000ABCD: [5:0] = 0x0D, [9:6] = 0xF, [15:10] = 0x2A
        (8, 0x0000_22D9, 0x8000_ABCD, 0, 0xFA8D_22D9),
        // ld.w %d0,0xF0001010: [5:0] = 0x10, [9:6] = 0, [13:10] = 4, [31:28] = F
        (9, 0x0000_0085, 0xF000_1010, 0, 0x0110_F085),
        // jne %d0,%d1 back by 8: disp15 = 0x7FFC, bit 31 is the opcode's
        (11, 0x8000_105F, 0x8000_0000, 0x8000_0008, 0xFFFC_105F),
        (11, 0x0000_105F, 0x8000_0010, 0x8000_0008, 0x0004_105F),
    ];

    fn kind(number: u8) -> Kind {
        match lookup(number) {
            Lookup::Apply(kind) => kind,
            other => panic!("type {number}: {other:?}"),
        }
    }

    #[test]
    fn words_match_hand_calculation() {
        for &(number, before, target, place, after) in CASES {
            let got = kind(number).apply(before, target, place);
            assert_eq!(got, Ok(after), "type {number} target {target:08x}");
        }
    }

    #[test]
    fn values_outside_the_field_are_rejected() {
        let cases = [
            (3, 0x8100_0000, 0x8000_0000), // +16 MiB is one step too far
            (3, 0x8000_0001, 0x8000_0000), // odd
            (4, 0x8020_0000, 0),           // bit 21
            (4, 0x8000_0001, 0),
            (9, 0xF000_4000, 0), // bit 14
            (11, 0x8000_8000, 0x8000_0000),
            (11, 0x8000_0003, 0x8000_0000),
        ];
        for (number, target, place) in cases {
            assert!(
                kind(number).apply(0, target, place).is_err(),
                "type {number} target {target:08x}"
            );
        }
        // The last values that do fit.
        assert!(kind(3).apply(0, 0x80FF_FFFE, 0x8000_0000).is_ok());
        assert!(kind(3).apply(0, 0x8000_0000, 0x8100_0000).is_ok());
        assert!(kind(11).apply(0, 0x8000_7FFE, 0x8000_0000).is_ok());
    }

    #[test]
    fn numbers_outside_the_table_are_unknown() {
        assert_eq!(lookup(0), Lookup::Ignore);
        assert_eq!(lookup(82), Lookup::Ignore);
        assert_eq!(lookup(5), Lookup::Unknown);
        assert_eq!(lookup(255), Lookup::Unknown);
    }
}
