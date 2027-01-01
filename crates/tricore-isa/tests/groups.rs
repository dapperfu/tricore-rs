//! The instruction groups share the opcode space without an overlap.
use tricore_isa::{decode, disassemble, length};

fn groups(word: u32) -> usize {
    [
        tricore_isa_alu::decode(word).is_some(),
        tricore_isa_bits::decode(word).is_some(),
        tricore_isa_mac::decode(word).is_some(),
        tricore_isa_mem::decode(word).is_some(),
        tricore_isa_flow::decode(word).is_some(),
        tricore_isa_fpu::decode(word).is_some(),
    ]
    .into_iter()
    .filter(|hit| *hit)
    .count()
}

fn check(word: u32) {
    let n = groups(word);
    assert!(n <= 1, "{n} groups decode 0x{word:08X}");
    let insn = decode(word);
    assert_eq!(insn.is_some(), n == 1, "0x{word:08X}");
    if let Some(insn) = insn {
        assert_eq!(insn.len, length(word));
        assert!(!disassemble(&insn, 0x8000_0000).is_empty());
    }
}

#[test]
fn every_16_bit_word_belongs_to_one_group_at_most() {
    (0..0x1_0000).filter(|w| w & 1 == 0).for_each(check);
}

/// All 32-bit opcodes with every value of the second opcode fields, for some register numbers.
#[test]
fn sampled_32_bit_words_belong_to_one_group_at_most() {
    for upper in 0..0x1_0000u32 {
        for opcode in (1..0x100).step_by(2) {
            let registers = (upper.wrapping_mul(0x9E37) >> 3 & 0xEE) << 8;
            check(upper << 16 | registers | opcode);
        }
    }
}
