//! Decoding and text against the black box objdump of binutils 2.40 (TriCore:V1_6_2). The
//! assembler turns every text of `words.txt` back into its word.

use tricore_isa_mac::{decode, disassemble};

const WORDS: &str = include_str!("data/words.txt");
const SECONDARY: &str = include_str!("data/secondary.txt");

fn lines(data: &str) -> impl Iterator<Item = &str> {
    data.lines().filter(|line| !line.starts_with('#'))
}

fn hex(text: &str) -> u32 {
    u32::from_str_radix(text, 16).unwrap()
}

#[test]
fn every_mnemonic_and_format_matches_objdump() {
    let mut mnemonics = std::collections::BTreeSet::new();
    for line in lines(WORDS) {
        let (word, text) = line.split_once('\t').unwrap();
        let (op, operands) = decode(hex(word)).unwrap_or_else(|| panic!("{line}"));
        assert_eq!(disassemble(op, &operands, 0), text, "{word}");
        mnemonics.insert(text.split(' ').next().unwrap());
    }
    // 10 of MUL, 14 each of MADD and MSUB, 6 each of MADDSU and MSUBAD.
    assert_eq!(mnemonics.len(), 50);
}

#[test]
fn accepts_exactly_the_secondary_opcodes_of_objdump() {
    for line in lines(SECONDARY) {
        let fields: Vec<u32> = line.split(' ').map(hex).collect();
        let [opcode, mask, accepted @ ..] = fields.as_slice() else {
            panic!("{line}");
        };
        for secondary in 0..0x1000 {
            let word = 0x2000_5300 | secondary << 16 | opcode;
            assert_eq!(
                decode(word).is_some(),
                accepted.contains(&(secondary & mask)),
                "{word:08x}"
            );
        }
    }
}

#[test]
fn leaves_other_opcode_bytes_to_other_groups() {
    let own: Vec<u32> = lines(SECONDARY)
        .map(|line| hex(&line[..2]))
        .chain([0xE2])
        .collect();
    for opcode in (0..0x100).filter(|opcode| !own.contains(opcode)) {
        for secondary in 0..0x1000 {
            assert_eq!(decode(secondary << 16 | opcode), None);
        }
    }
}

#[test]
fn short_form_ignores_the_following_halfword() {
    assert_eq!(decode(0xFFFF_53E2), decode(0x53E2));
}

#[test]
fn decoded_operations_survive_serialization() {
    for line in lines(WORDS) {
        let decoded = decode(hex(line.split('\t').next().unwrap())).unwrap();
        let bytes = postcard::to_stdvec(&decoded).unwrap();
        assert_eq!(postcard::from_bytes(&bytes), Ok(decoded));
    }
}
