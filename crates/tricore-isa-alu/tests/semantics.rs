//! Results and flags against values that were worked out by hand.

mod common;

use common::run;
use tricore_base::{Regs, Trap};
use tricore_isa_alu::{decode, disassemble};

const FLAGS: [(&str, u32); 5] = [
    ("c", 1 << 31),
    ("v", 1 << 30),
    ("sv", 1 << 29),
    ("av", 1 << 28),
    ("sav", 1 << 27),
];

/// Applies `d3=1f v sv` to a register state.
fn apply(regs: &mut Regs, settings: &str) {
    for item in settings.split_whitespace() {
        if let Some((register, value)) = item.split_once('=') {
            let n: usize = register[1..].parse().expect("register number");
            regs.d[n] = u32::from_str_radix(value, 16).expect("hex value");
        } else {
            let flag = FLAGS.iter().find(|(name, _)| *name == item);
            regs.psw.0 |= flag.expect("flag name").1;
        }
    }
}

#[test]
fn table() {
    let lines = include_str!("data/semantics.txt").lines();
    for line in lines.filter(|line| !line.starts_with('#')) {
        let mut columns = line.split('|').map(str::trim);
        let mut column = || columns.next().expect("three columns");
        let (word, text) = column().split_once(' ').expect("word and text");
        let word = u32::from_str_radix(word, 16).expect("hex word");
        let (op, o) = decode(word).expect(line);
        assert_eq!(disassemble(op, &o, 0), text);

        let mut regs = Regs::default();
        apply(&mut regs, column());
        let mut expected = regs.clone();
        expected.psw.0 = 0;
        apply(&mut expected, column());
        assert_eq!(run(word, &mut regs), Ok(()), "{line}");
        assert_eq!(regs, expected, "{line}");
    }
}

#[test]
fn odd_register_for_a_pair_is_an_operand_trap() {
    // mov %e15,-1 | mov %e5,%d0 | mov %e5,%d0,%d0 | mov %e5,1 | ixmax %e5,%e4,%d0 | ixmax %e4,%e5,%d1
    let words = [
        0xFFD2,
        0x5800_000B,
        0x5810_000B,
        0x5000_10FB,
        0x54A0_006B,
        0x45A0_106B,
    ];
    for word in words {
        let mut regs = Regs::default();
        assert_eq!(run(word, &mut regs), Err(Trap::OPD), "{word:08x}");
        assert_eq!(regs, Regs::default());
    }
}
