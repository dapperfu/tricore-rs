//! Decoder and disassembler against the output of the GNU disassembler.

use std::collections::BTreeSet;
use tricore_isa_alu::{decode, disassemble};

/// Count of the distinct mnemonics that belong to this group.
const MNEMONICS: usize = 114;

fn words() -> impl Iterator<Item = (u32, &'static str)> {
    include_str!("data/words.txt")
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| {
            let (word, text) = line.split_once(' ').expect("word and text");
            (u32::from_str_radix(word, 16).expect("hex word"), text)
        })
}

#[test]
fn text_matches_objdump() {
    for (word, text) in words() {
        let ours = decode(word).map_or("-".into(), |(op, o)| disassemble(op, &o, 0));
        assert_eq!(ours, text, "{word:08x}");
    }
}

#[test]
fn every_mnemonic_is_covered() {
    let names: BTreeSet<_> = words()
        .filter_map(|(_, text)| text.split(' ').next())
        .filter(|name| *name != "-")
        .collect();
    assert_eq!(names.len(), MNEMONICS, "{names:?}");
}

#[test]
fn operation_survives_serialization() {
    for (op, o) in words().filter_map(|(word, _)| decode(word)) {
        let bytes = postcard::to_stdvec(&(op, o)).expect("serialize");
        assert_eq!(postcard::from_bytes(&bytes), Ok((op, o)));
    }
}
