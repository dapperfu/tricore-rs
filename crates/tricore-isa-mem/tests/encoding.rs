//! Decoding and assembler text against words captured from the black box objdump.

use tricore_isa_mem::{decode, disassemble};

fn text(word: u32) -> String {
    match decode(word) {
        Some((op, o)) => disassemble(op, &o, 0),
        None => "-".into(),
    }
}

#[test]
fn matches_objdump() {
    let mut count = 0;
    for line in include_str!("data/objdump.txt").lines() {
        if line.starts_with('#') {
            continue;
        }
        let (word, expected) = line.split_once('\t').expect("word and text");
        let word = u32::from_str_radix(word, 16).expect("hexadecimal word");
        assert_eq!(text(word), expected, "{word:08x}");
        count += 1;
    }
    assert_eq!(count, 5027);
}

#[test]
fn the_data_covers_every_mnemonic() {
    let data = include_str!("data/objdump.txt");
    let mut names: Vec<&str> = data
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split(['\t', ' ']).nth(1))
        .filter(|n| *n != "-")
        .collect();
    names.sort_unstable();
    names.dedup();
    let expected = "add.a addih.a addsc.a addsc.at cachea.i cachea.w cachea.wi cachei.i cachei.w \
        cachei.wi cmpswap.w eq.a eqz.a ge.a ld.a ld.b ld.bu ld.d ld.da ld.h ld.hu ld.q ld.w ldlcx \
        ldmst lducx lea lha lt.a mov.a mov.aa mov.d movh.a ne.a nez.a st.a st.b st.d st.da st.h \
        st.q st.t st.w stlcx stucx sub.a swap.w swapmsk.w";
    assert_eq!(names.join(" "), expected);
}
