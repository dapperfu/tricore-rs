//! Edge cases with results derived by hand or published with the algorithm.
mod common;

use common::{binary, flags, regs, run, run_word, unary};
use tricore_base::{Flow, Trap};

const C: u32 = 16;
const V: u32 = 8;
const SV: u32 = 4;
const AV: u32 = 2;
const SAV: u32 = 1;

#[test]
fn sha_result_and_flags() {
    for (value, count, result, expected) in [
        (0x4000_0000, 1, 0x8000_0000, V | SV | AV | SAV),
        (0xC000_0000, 1, 0x8000_0000, C | AV | SAV),
        (0x8000_0001, -1, 0xC000_0000, C),
        (0x8000_0000, -31, 0xFFFF_FFFF, 0),
        (0xFFFF_FFFF, -32, 0xFFFF_FFFF, C),
        (0x7FFF_FFFF, -32, 0, C),
        (0, -32, 0, 0),
        (0x7FFF_FFFF, 0, 0x7FFF_FFFF, AV | SAV),
        (1, 31, 0x8000_0000, V | SV | AV | SAV),
        (2, 31, 0, C | V | SV),
        (0xFFFF_FFFF, 31, 0x8000_0000, C | AV | SAV),
        // Only the low 6 bits of the count are used.
        (4, 0x0FFF_FF7F, 2, 0),
    ] {
        let mut r = regs(&[(3, value), (4, count as u32)]);
        assert_eq!(run("sha %d2,%d3,%d4", &mut r), Ok(Flow::Next));
        assert_eq!((r.d[2], flags(&r)), (result, expected), "{value:x} {count}");
    }
}

#[test]
fn sha_clears_carry_and_keeps_sticky_flags() {
    let mut r = regs(&[(3, 1)]);
    r.psw.0 = 0xF800_0B80;
    run("sha %d2,%d3,5", &mut r).unwrap();
    assert_eq!((r.d[2], r.psw.0), (32, 0x2800_0B80));
}

#[test]
fn shas_saturates_and_keeps_carry() {
    for carry in [0, C] {
        for (value, count, result, expected) in [
            (0x4000_0000, 1, 0x7FFF_FFFF, V | SV | AV | SAV),
            (0xA000_0000, 2, 0x8000_0000, V | SV | AV | SAV),
            (0xFFFF_FFFE, 31, 0x8000_0000, V | SV),
            (0xFFFF_FFFF, 31, 0x8000_0000, AV | SAV),
            (0xFFFF_FFF1, -2, 0xFFFF_FFFC, 0),
        ] {
            let mut r = regs(&[(3, value), (4, count as u32)]);
            r.psw.0 = carry << 27;
            run("shas %d2,%d3,%d4", &mut r).unwrap();
            assert_eq!((r.d[2], flags(&r)), (result, expected | carry), "{value:x}");
        }
    }
}

#[test]
fn logical_and_halfword_shifts_keep_flags() {
    for (name, value, count, result) in [
        ("sh", 0x8000_0001, 1, 2),
        ("sh", 0x8000_0001, -1, 0x4000_0000),
        ("sh", 0xFFFF_FFFF, -32, 0),
        ("sh.h", 0x8001_4001, 1, 0x0002_8002),
        ("sh.h", 0x8001_4001, -1, 0x4000_2000),
        ("sh.h", 0xFFFF_FFFF, -16, 0),
        ("sh.h", 0xFFFF_FFFF, 15, 0x8000_8000),
        ("sha.h", 0x8001_4001, 1, 0x0002_8002),
        ("sha.h", 0x8001_4001, -1, 0xC000_2000),
        ("sha.h", 0x8000_7FFF, -16, 0xFFFF_0000),
    ] {
        let mut r = regs(&[(3, value), (4, count as u32)]);
        r.psw.0 = 0xA800_0000;
        run(&format!("{name} %d2,%d3,%d4"), &mut r).unwrap();
        assert_eq!((r.d[2], r.psw.0), (result, 0xA800_0000), "{name} {value:x}");
    }
}

#[test]
fn short_shifts_work_in_place() {
    let mut r = regs(&[(15, 0x8000_0000), (2, 3)]);
    run("sh %d15,-8", &mut r).unwrap();
    assert_eq!(r.d[15], 0x0080_0000);
    run("sha %d2,5", &mut r).unwrap();
    assert_eq!(r.d[2], 96);
}

#[test]
fn shuffle_selects_and_reflects_bytes() {
    for (text, source, target, result) in [
        ("shuffle %d2,%d3,0", 3, 2, 0x4444_4444),
        ("shuffle %d15,%d0,27", 0, 15, 0x4433_2211),
        ("shuffle %d0,%d15,228", 15, 0, 0x1122_3344),
        // Control 0x1FF and 0x100: 0x11 reversed is 0x88, and 0x44 reversed is 0x22.
        ("shuffle %d9,%d4,-1", 4, 9, 0x8888_8888),
        ("shuffle %d1,%d1,-256", 1, 1, 0x2222_2222),
    ] {
        let mut r = regs(&[(source, 0x1122_3344)]);
        run(text, &mut r).unwrap();
        assert_eq!(r.d[target], result, "{text}");
    }
}

#[test]
fn field_formats() {
    let source = 0xFEDC_BA98;
    for (text, result) in [
        ("extr %d2,%d3,4,5", 9),
        ("extr.u %d2,%d3,4,5", 9),
        ("insert %d2,%d3,%d6,4,5", 0xFEDC_BAF8),
        ("insert %d2,%d3,6,4,5", 0xFEDC_BA68),
    ] {
        let mut r = regs(&[(3, source), (6, 0xFFFF_FFEF)]);
        run(text, &mut r).unwrap();
        assert_eq!(r.d[2], result, "{text}");
    }
    for (text, width, result) in [
        ("extr %d2,%d3,%e4", 8, 0xFFFF_FFBA),
        ("extr.u %d2,%d3,%e4", 8, 0xBA),
        ("extr.u %d2,%d3,%e4", 0, 0),
        ("insert %d2,%d3,%d6,%e4", 8, 0xFEDC_5598),
        ("insert %d2,%d3,6,%e4", 8, 0xFEDC_0698),
        ("insert %d2,%d3,6,%e4", 0, source),
    ] {
        // Bits above the 5-bit position and width are ignored.
        let mut r = regs(&[(3, source), (4, 0x28), (5, 0x40 | width), (6, 0xAA55)]);
        run(text, &mut r).unwrap();
        assert_eq!(r.d[2], result, "{text}");
    }
    let mut r = regs(&[(3, source), (5, 12), (6, 0x2A)]);
    run("extr %d2,%d3,%d5,6", &mut r).unwrap();
    assert_eq!(r.d[2], 0xB);
    run("insert %d2,%d3,%d6,%d5,7", &mut r).unwrap();
    assert_eq!(r.d[2], 0xFEDA_AA98);
}

#[test]
fn imask_formats() {
    for (text, low, high) in [
        ("imask %e2,%d3,4,5", 0xFFFF_FFF0, 0x1F0),
        ("imask %e2,3,4,5", 0x30, 0x1F0),
        ("imask %e2,%d3,%d4,5", 0xFF00_0000, 0x1F00_0000),
        ("imask %e2,3,%d4,5", 0x0300_0000, 0x1F00_0000),
    ] {
        let mut r = regs(&[(3, u32::MAX), (4, 24)]);
        run(text, &mut r).unwrap();
        assert_eq!((r.d[2], r.d[3]), (low, high), "{text}");
    }
}

#[test]
fn undefined_fields_are_reported() {
    for (text, pos, width) in [
        ("extr %d2,%d3,%e4", 0, 0),
        ("extr %d2,%d3,%e4", 31, 2),
        ("extr.u %d2,%d3,%e4", 2, 31),
        ("insert %d2,%d3,%d6,%e4", 16, 17),
    ] {
        let mut r = regs(&[(4, pos), (5, width)]);
        let before = r.clone();
        assert!(matches!(run(text, &mut r), Err(Trap::Unsupported(_))));
        assert_eq!(r, before);
    }
}

#[test]
fn dextr_uses_five_bits_of_the_position() {
    let mut r = regs(&[(3, 0x1234_5678), (4, 0x9ABC_DEF0)]);
    for (count, result) in [
        (0, 0x1234_5678),
        (8, 0x3456_789A),
        (32, 0x1234_5678),
        (4u32.wrapping_neg(), 0x89AB_CDEF),
    ] {
        r.d[5] = count;
        run("dextr %d2,%d3,%d4,%d5", &mut r).unwrap();
        assert_eq!(r.d[2], result);
    }
    run("dextr %d2,%d3,%d4,5", &mut r).unwrap();
    assert_eq!(r.d[2], 0x468A_CF13);
}

/// Output for the inputs (D3 bit 4, D5 bit 6) = 00, 01, 10, 11.
const GATES: [(&str, [u32; 4]); 8] = [
    ("and", [0, 0, 0, 1]),
    ("or", [0, 1, 1, 1]),
    ("nor", [1, 0, 0, 0]),
    ("andn", [0, 0, 1, 0]),
    ("nand", [1, 1, 1, 0]),
    ("orn", [1, 0, 1, 1]),
    ("xnor", [1, 0, 0, 1]),
    ("xor", [0, 1, 1, 0]),
];

#[test]
fn bit_logic_truth_tables() {
    for (gate, table) in GATES {
        for (i, output) in (0u32..).zip(table) {
            for old in [0xFFFF_FFFE, 0xFFFF_FFFF] {
                let check = |prefix: &str, expected: u32| {
                    let mut r = regs(&[(3, (i >> 1) << 4), (5, (i & 1) << 6), (2, old)]);
                    run(&format!("{prefix}{gate}.t %d2,%d3,4,%d5,6"), &mut r).unwrap();
                    assert_eq!(r.d[2], expected, "{prefix}{gate}.t {i}");
                    assert_eq!(r.psw.0, 0);
                };
                check("", output);
                check("sh.", old.wrapping_mul(2) + output);
                if ["and", "or", "nor", "andn"].contains(&gate) {
                    check("and.", 0xFFFF_FFFE + (old & 1) * output);
                    check("or.", 0xFFFF_FFFE + (old & 1).max(output));
                }
            }
        }
    }
}

#[test]
fn single_bit_inserts() {
    for (source, ins, insn) in [(1 << 6, 0xFF1F, 0xFF0F), (!(1 << 6), 0xFF0F, 0xFF1F)] {
        let mut r = regs(&[(3, 0xFF0F), (5, source)]);
        run("ins.t %d2,%d3,4,%d5,6", &mut r).unwrap();
        assert_eq!(r.d[2], ins);
        run("insn.t %d2,%d3,4,%d5,6", &mut r).unwrap();
        assert_eq!(r.d[2], insn);
    }
}

#[test]
fn counting() {
    for (name, value, result) in [
        ("clz", 0, 32),
        ("clz", 0x0000_8000, 16),
        ("clo", u32::MAX, 32),
        ("clo", 0x7FFF_FFFF, 0),
        ("cls", 0, 31),
        ("cls", u32::MAX, 31),
        ("cls", 0x4000_0000, 0),
        ("cls", 0xFFFF_0000, 15),
        ("clz.h", 0x0000_0100, 0x0010_0007),
        ("clo.h", 0xFFFF_F000, 0x0010_0004),
        ("cls.h", 0x0000_8000, 0x000F_0000),
        ("cls.h", 0xFFFE_2000, 0x000E_0001),
        ("popcnt.w", 0xF000_0101, 6),
        ("popcnt.w", u32::MAX, 32),
        ("parity", 0x0103_07FF, 0x0100_0100),
    ] {
        assert_eq!(unary(name, value), result, "{name} {value:x}");
    }
}

#[test]
fn merge_and_split() {
    assert_eq!(binary("bmerge", 0xABCD_FFFF, 0), 0xAAAA_AAAA);
    assert_eq!(binary("bmerge", 0, 0xABCD_FFFF), 0x5555_5555);
    assert_eq!(binary("bmerge", 0x8000, 0x0001), 0x8000_0001);
    let mut r = regs(&[(3, 0xAAAA_AAAB)]);
    run("bsplit %e2,%d3", &mut r).unwrap();
    assert_eq!((r.d[2], r.d[3]), (1, 0xFFFF));
}

/// The published check value of a CRC is the one over these characters.
const CHECK: &[u8; 9] = b"123456789";

#[test]
fn crc32_check_value() {
    let byte = |seed, data: u8| binary("crc32.b", seed, 0xABCD_EF00 | u32::from(data));
    assert_eq!(CHECK.iter().fold(0, |s, &b| byte(s, b)), 0xCBF4_3926);
    let big = binary("crc32", binary("crc32", 0, 0x3132_3334), 0x3536_3738);
    assert_eq!(byte(big, b'9'), 0xCBF4_3926);
    let little = binary("crc32l.w", binary("crc32l.w", 0, 0x3433_3231), 0x3837_3635);
    assert_eq!(byte(little, b'9'), 0xCBF4_3926);
}

/// Header checksums that the code examples of Infineon store in their boot mode headers
/// (`Ifx_Cfg_SswBmhd.c` of TC3xx, `BootModeHeader_0` of TC2xx), over the words before them.
#[test]
fn crc32_of_boot_mode_headers() {
    let headers: [(&[u32], u32); 2] = [
        (&[0xB359_00FE, 0xA000_0000], 0x3179_5570),
        (&[0, 0xB359_0070, 0, 0, 0, 0], 0x791E_B864),
    ];
    for (words, expected) in headers {
        let crc = words.iter().fold(0, |seed, &w| binary("crc32", seed, w));
        assert_eq!(crc, expected);
    }
}

fn crcn(seed: u32, control: u32, data: impl IntoIterator<Item = u32>) -> u32 {
    data.into_iter().fold(seed, |seed, data| {
        let mut r = regs(&[(3, seed), (4, control), (5, data)]);
        run("crcn %d2,%d3,%d4,%d5", &mut r).unwrap();
        r.d[2]
    })
}

/// Catalogue entries without reflection, or with the published value reflected back.
#[test]
fn crcn_check_values() {
    let bytes = || CHECK.iter().map(|&b| b.into());
    assert_eq!(crcn(0, 0x0007_7007, bytes()), 0xF4, "CRC-8/SMBUS");
    // The parameters and the seed of iLLD for the TLF4D985, which inverts the result later.
    assert_eq!(crcn(0xFF, 0x001D_7007, bytes()), 0x4B ^ 0xFF, "SAE J1850");
    assert_eq!(crcn(0, 0x001D_7207, bytes()), 0x4B, "SAE J1850, inverting");
    assert_eq!(crcn(0, 0x1021_F007, bytes()), 0x31C3, "CRC-16/XMODEM");
    assert_eq!(
        crcn(0xFFFF, 0x1021_F007, bytes()),
        0x29B1,
        "CRC-16/IBM-3740"
    );
    assert_eq!(crcn(0, 0x1021_F207, bytes()), 0xD64E, "CRC-16/GENIBUS");
    assert_eq!(crcn(7, 0x0003_2207, bytes()), 4, "CRC-3/GSM");
    let arc = u32::from(0xBB3D_u16.reverse_bits());
    assert_eq!(crcn(0, 0x8005_F107, bytes()), arc, "CRC-16/ARC");
}

#[test]
fn crcn_narrow_data_and_ignored_bits() {
    let nibbles = CHECK.iter().flat_map(|&b| [u32::from(b >> 4), b.into()]);
    assert_eq!(crcn(0, 0x1021_F003, nibbles), 0x31C3);
    let bytes = CHECK.iter().map(|&b| 0xFFFF_FF00 | u32::from(b));
    assert_eq!(crcn(0xFFFF_FF00, 0xFF07_7007, bytes), 0xF4);
}

#[test]
fn division_edge_cases() {
    let (min, max, minus_one) = (1 << 31, i32::MAX as u32, u32::MAX);
    let overflow = C | V | SV;
    for (name, n, d, quotient, remainder, expected) in [
        ("div", 7, 2, 3, 1, C),
        ("div", -7i32 as u32, 2, -3i32 as u32, minus_one, C),
        ("div", 0, 0, max, 0, overflow),
        ("div", minus_one, 0, min, 0, overflow),
        ("div", min, minus_one, max, 0, overflow),
        ("div", min, 1, min, 0, C),
        ("div.u", min, minus_one, 0, min, C),
        ("div.u", 5, 0, minus_one, 0, overflow),
        ("dvinit", min, minus_one, min, minus_one, overflow),
        ("dvinit", 5, 0, 5, 0, overflow),
        ("dvinit.u", min, minus_one, min, 0, C),
        ("dvinit.u", min, 0, min, 0, overflow),
        ("dvinit.h", 0xFFFF_8000, minus_one, min, minus_one, overflow),
        ("dvinit.h", 5, minus_one, 0x0005_FFFF, 0, C),
        ("dvinit.hu", 0xFFFF, 1, 0xFFFF_0000, 0, C),
        ("dvinit.b", 0xFFFF_FF80, minus_one, min, minus_one, overflow),
        ("dvinit.b", 5, minus_one, 0x05FF_FFFF, 0, C),
        ("dvinit.bu", 0x80, 1, min, 0, C),
    ] {
        let mut r = regs(&[(3, n), (4, d)]);
        r.psw.0 = (C | AV) << 27;
        run(&format!("{name} %e2,%d3,%d4"), &mut r).unwrap();
        assert_eq!(
            (r.d[2], r.d[3], flags(&r)),
            (quotient, remainder, expected),
            "{name} {n:x} {d:x}"
        );
    }
}

#[test]
fn unpack_classes() {
    for (value, exponent, mantissa) in [
        (0x3F80_0000, 0, 0x4000_0000),
        (0xC020_0000, 1, 0x5000_0000),
        (0x7F80_0000, 255, 0),
        (0x7FC0_0000, 255, 0x2000_0000),
        (0x0000_0001, -126, 0x80),
        (0x8000_0000, -127, 0),
    ] {
        let mut r = regs(&[(3, value)]);
        run("unpack %e2,%d3", &mut r).unwrap();
        assert_eq!((r.d[3] as i32, r.d[2]), (exponent, mantissa), "{value:x}");
    }
}

#[test]
fn pack_rounds_and_handles_special_cases() {
    for (exponent, mantissa, sticky, result) in [
        (-1, 0x8000_0000, false, 0x3F80_0000),
        (-1, 0x8000_0080, false, 0x3F80_0000),
        (-1, 0x8000_0080, true, 0x3F80_0001),
        (-1, 0x8000_0081, false, 0x3F80_0001),
        (-1, 0x8000_0180, false, 0x3F80_0002),
        (-1, 0xFFFF_FF80, false, 0x4000_0000),
        (126, 0xFFFF_FF80, false, 0x7F80_0000),
        (127, 0x8000_0000, false, 0x7F80_0000),
        (-128, 0xFFFF_FFFF, false, 0),
        (-127, 0x7FFF_FF80, false, 0x0080_0000),
        (-127, 0x0000_0100, false, 1),
        (5, 0, true, 0),
        (255, 0, false, 0x7F80_0000),
        (255, 0x4000_0000, false, 0x7FC0_0000),
    ] {
        for sign in [0, 0x8000_0000] {
            let mut r = regs(&[(4, mantissa), (5, exponent as u32), (3, sign | 0x1234)]);
            r.psw.set_c(sticky);
            // pack %d2,%e4,%d3
            run_word(0x2400_036B, &mut r).unwrap();
            assert_eq!(r.d[2], sign | result, "{exponent} {mantissa:x}");
        }
    }
}

#[test]
fn odd_pairs_are_invalid_operands() {
    // dvinit %e3,%d3,%d4 / dvstep %e3,%e4,%d5 / dvstep %e2,%e5,%d5 / extr %d2,%d3,%e5
    for word in [0x31A0_434B, 0x34F0_506B, 0x25F0_506B, 0x2540_0317] {
        let mut r = regs(&[(3, 9), (4, 2)]);
        let before = r.clone();
        assert_eq!(run_word(word, &mut r), Err(Trap::OPD), "{word:08x}");
        assert_eq!(r, before);
    }
}
