//! Encodings against words and texts captured from objdump.
use std::collections::BTreeSet;
use tricore_isa_flow::{decode, disassemble};

fn rows(data: &str) -> impl Iterator<Item = (u32, u32, &str)> {
    data.lines().filter(|l| !l.starts_with('#')).map(|l| {
        let mut f = l.split('\t');
        let mut next = || f.next().expect("three columns");
        let number = |s| u32::from_str_radix(s, 16).expect("hexadecimal");
        (number(next()), number(next()), next())
    })
}

#[test]
fn text_is_that_of_objdump() {
    for (word, pc, text) in rows(include_str!("data/objdump.txt")) {
        let (op, o) = decode(word).unwrap_or_else(|| panic!("{word:08x} {text}"));
        assert_eq!(disassemble(op, &o, pc), text, "{word:08x}");
    }
}

#[test]
fn every_mnemonic_is_covered() {
    let seen: BTreeSet<_> = rows(include_str!("data/objdump.txt"))
        .filter_map(|(_, _, text)| text.split(' ').next())
        .collect();
    let all = "j ja ji jl jla jli jeq jne jge jge.u jlt jlt.u jgez jgtz jlez jltz jned jnei jz \
               jnz jz.t jnz.t jeq.a jne.a jz.a jnz.a loop loopu call calla calli fcall fcalla \
               fcalli ret fret rfe rfm bisr svlcx rslcx syscall trapv trapsv debug nop isync \
               dsync enable disable restore mfcr mtcr wait rstv";
    assert_eq!(seen, all.split_whitespace().collect());
}

#[test]
fn reserved_fields_are_not_decoded() {
    for (word, _, text) in rows(include_str!("data/other.txt")) {
        assert_eq!(decode(word), None, "{word:08x} {text}");
    }
}

/// objdump does not know these TC1.6.2 registers, or has them at other offsets. The names and
/// offsets are from iLLD IfxCpu_reg.h.
#[test]
fn special_registers_have_the_names_of_the_device() {
    for (offset, name) in [(0xFD44, "dcx"), (0xFD48, "dbgtcr"), (0x8100, "pma0")] {
        let (op, o) = decode(0x4D | offset << 12).expect("MFCR");
        assert_eq!(disassemble(op, &o, 0), format!("mfcr %d0,${name}"));
    }
}
