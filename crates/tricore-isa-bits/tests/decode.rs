mod common;

use common::corpus;
use std::collections::BTreeSet;
use tricore_base::Operands;
use tricore_isa_bits::{Op, decode, disassemble};

/// CRC32B.W has its older name `crc32`.
const MNEMONICS: &str = "sh sha shas sh.h sha.h shuffle extr extr.u insert imask dextr \
    clz clo cls clz.h clo.h cls.h bmerge bsplit parity popcnt.w crc32.b crc32 crc32l.w crcn \
    dvinit dvinit.u dvinit.b dvinit.bu dvinit.h dvinit.hu dvstep dvstep.u dvadj div div.u \
    pack unpack ins.t insn.t and.t nand.t or.t nor.t xor.t xnor.t andn.t orn.t \
    and.and.t and.andn.t and.nor.t and.or.t or.and.t or.andn.t or.nor.t or.or.t \
    sh.and.t sh.andn.t sh.nand.t sh.nor.t sh.or.t sh.orn.t sh.xnor.t sh.xor.t";

#[test]
fn agrees_with_objdump() {
    for (word, text) in corpus() {
        let ours = decode(word).map(|(op, o)| disassemble(op, &o, 0));
        assert_eq!(ours.as_deref(), text, "{word:08x}");
    }
}

#[test]
fn corpus_has_every_mnemonic() {
    let names: BTreeSet<_> = corpus()
        .filter_map(|(_, text)| text?.split(' ').next())
        .collect();
    assert_eq!(names, MNEMONICS.split_whitespace().collect());
}

#[test]
fn ignores_the_halfword_after_a_short_instruction() {
    assert_eq!(decode(0xFFFF_5206), decode(0x5206));
}

#[test]
fn operations_survive_serialization() {
    for insn in corpus().filter_map(|(word, _)| decode(word)) {
        let bytes = postcard::to_stdvec(&insn).unwrap();
        assert_eq!(postcard::from_bytes::<(Op, Operands)>(&bytes), Ok(insn));
    }
}
