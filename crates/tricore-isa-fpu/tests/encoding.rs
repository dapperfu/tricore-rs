//! Decoder and disassembler against words captured from an assembler and a disassembler.

use std::collections::BTreeSet;
use tricore_isa_fpu::{Op, decode, disassemble};

fn captured() -> impl Iterator<Item = (u32, &'static str)> {
    include_str!("data/encodings.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let (word, text) = line.split_once(' ').unwrap();
            (u32::from_str_radix(word, 16).unwrap(), text)
        })
}

#[test]
fn words_read_as_objdump_reads_them() {
    for (word, expected) in captured() {
        let text = decode(word).map(|(op, o)| disassemble(op, &o, 0));
        assert_eq!(text.as_deref().unwrap_or("-"), expected, "{word:08x}");
    }
}

#[test]
fn every_mnemonic_is_captured() {
    let names: BTreeSet<&str> = captured()
        .filter_map(|(_, text)| text.split_once(' ').map(|(name, _)| name))
        .collect();
    assert_eq!(names.len(), 20, "{names:?}");
}

#[test]
fn a_16_bit_word_is_of_another_group() {
    for word in (0..=0xFFFF).step_by(2) {
        assert_eq!(decode(word), None);
    }
}

#[test]
fn operations_survive_a_snapshot() {
    for (op, _) in captured().filter_map(|(word, _)| decode(word)) {
        let bytes = postcard::to_stdvec(&op).unwrap();
        assert_eq!(postcard::from_bytes::<Op>(&bytes).unwrap(), op);
    }
}
