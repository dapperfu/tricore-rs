//! Execution against an array memory. Expected values are calculated by hand.

use std::ops::Range;
use tricore_base::{Env, Flow, Psw, Regs, Trap, TrapClass};
use tricore_isa_mem::{decode, execute};
use tricore_memory::Width;

const BASE: u32 = 0x7000_0000;
const FAULT: Trap = Trap::new(TrapClass::Bus, 2);

/// 256 bytes of memory at `BASE`. An access outside or into the hole is a data trap. Accesses
/// above a byte need half word alignment, as in the scratchpad.
struct Memory {
    bytes: [u8; 256],
    hole: Range<u32>,
    /// Accesses in order: write, offset, size.
    log: Vec<(bool, u32, u32)>,
}

impl Memory {
    /// Byte n holds the value n.
    fn new() -> Self {
        Memory {
            bytes: std::array::from_fn(|i| i as u8),
            hole: 0..0,
            log: Vec::new(),
        }
    }
    fn range(&self, addr: u32, size: u32) -> Result<Range<usize>, Trap> {
        if !addr.is_multiple_of(size.min(2)) {
            return Err(Trap::ALN);
        }
        let start = addr.wrapping_sub(BASE);
        if start >= 256
            || start + size > 256
            || (start..start + size).any(|i| self.hole.contains(&i))
        {
            return Err(FAULT);
        }
        Ok(start as usize..(start + size) as usize)
    }
    fn word(&self, offset: usize) -> u32 {
        u32::from_le_bytes(self.bytes[offset..offset + 4].try_into().unwrap())
    }
    fn set_word(&mut self, offset: usize, value: u32) {
        self.bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }
}

impl Env for Memory {
    fn read(&mut self, _: &Regs, addr: u32, width: Width) -> Result<u64, Trap> {
        let range = self.range(addr, width.bytes())?;
        self.log.push((false, addr - BASE, width.bytes()));
        Ok(self.bytes[range]
            .iter()
            .rev()
            .fold(0, |v, b| v << 8 | u64::from(*b)))
    }
    fn write(&mut self, _: &Regs, addr: u32, width: Width, data: u64) -> Result<(), Trap> {
        let range = self.range(addr, width.bytes())?;
        self.log.push((true, addr - BASE, width.bytes()));
        let size = range.len();
        self.bytes[range].copy_from_slice(&data.to_le_bytes()[..size]);
        Ok(())
    }
    fn modify(
        &mut self,
        regs: &Regs,
        addr: u32,
        f: &mut dyn FnMut(u32) -> u32,
    ) -> Result<u32, Trap> {
        if !addr.is_multiple_of(4) {
            return Err(Trap::ALN);
        }
        let old = self.read(regs, addr, Width::Word)? as u32;
        self.write(regs, addr, Width::Word, u64::from(f(old)))?;
        Ok(old)
    }
    fn read_context(&mut self, _: u32) -> Result<u32, Trap> {
        unreachable!("explicit context instructions use data accesses")
    }
    fn write_context(&mut self, _: u32, _: u32) -> Result<(), Trap> {
        unreachable!("explicit context instructions use data accesses")
    }
    fn read_csfr(&mut self, _: &Regs, _: u16) -> Result<u32, Trap> {
        unreachable!()
    }
    fn write_csfr(&mut self, _: &mut Regs, _: u16, _: u32) -> Result<(), Trap> {
        unreachable!()
    }
}

/// Distinct register values: D[n] = 0xD0D0_00nn, A[n] = 0xA0A0_00nn. Supervisor, GW clear.
fn regs() -> Regs {
    let mut psw = Psw::RESET;
    psw.set_gw(false);
    Regs {
        d: std::array::from_fn(|n| 0xD0D0_0000 + n as u32),
        a: std::array::from_fn(|n| 0xA0A0_0000 + n as u32),
        psw,
        ..Default::default()
    }
}

fn run(word: u32, regs: &mut Regs, memory: &mut Memory) -> Result<(), Trap> {
    let (op, o) = decode(word).expect("instruction of this group");
    let len = if word & 1 == 0 { 2 } else { 4 };
    let flow = execute(op, &o, len, regs, memory)?;
    assert_eq!(flow, Flow::Next);
    Ok(())
}

/// Runs an instruction that traps, and checks that no register changed.
fn trap(word: u32, regs: &Regs, memory: &mut Memory) -> Trap {
    let mut after = regs.clone();
    let trap = run(word, &mut after, memory).expect_err("trap");
    assert_eq!(&after, regs, "{word:08x}");
    trap
}

/// BO format.
fn bo(op1: u32, op2: u32, data: u32, base: u32, offset: i32) -> u32 {
    let offset = offset as u32 & 0x3FF;
    op1 | data << 8 | base << 12 | (offset & 63) << 16 | op2 << 22 | (offset >> 6) << 28
}

/// ABS format.
fn abs(op1: u32, op2: u32, data: u32, address: u32) -> u32 {
    let (segment, offset) = (address >> 28, address & 0x3FFF);
    op1 | data << 8
        | segment << 12
        | (offset & 63) << 16
        | (offset >> 10) << 22
        | op2 << 26
        | (offset >> 6 & 15) << 28
}

/// A2 and A3 as a circular or bit-reverse pair on the start of the memory.
fn paired(low: u32, high: u32) -> Regs {
    let mut r = regs();
    r.a[2] = BASE;
    r.a[3] = high << 16 | low;
    r
}

#[test]
fn loads_extend_by_type() {
    let mut m = Memory::new();
    m.bytes[0x20..0x28].copy_from_slice(&[0x80, 0xFF, 0x34, 0x12, 1, 2, 3, 4]);
    // ld.b, ld.bu, ld.h, ld.hu, ld.w, ld.q with [a4]0x20
    let cases = [
        (0x20, 0xFFFF_FF80),
        (0x21, 0x80),
        (0x22, 0xFFFF_FF80),
        (0x23, 0xFF80),
        (0x24, 0x1234_FF80),
        (0x28, 0xFF80_0000),
    ];
    for (op2, expected) in cases {
        let mut r = regs();
        r.a[4] = BASE;
        run(bo(0x09, op2, 6, 4, 0x20), &mut r, &mut m).unwrap();
        assert_eq!(r.d[6], expected, "{op2:x}");
        assert_eq!(r.a[4], BASE);
    }
    let mut r = regs();
    r.a[4] = BASE;
    run(bo(0x09, 0x25, 6, 4, 0x20), &mut r, &mut m).unwrap();
    assert_eq!((r.d[6], r.d[7]), (0x1234_FF80, 0x0403_0201));
    run(bo(0x09, 0x27, 6, 4, 0x20), &mut r, &mut m).unwrap();
    assert_eq!((r.a[6], r.a[7]), (0x1234_FF80, 0x0403_0201));
    run(bo(0x09, 0x26, 12, 4, 0x24), &mut r, &mut m).unwrap();
    assert_eq!(r.a[12], 0x0403_0201);
}

#[test]
fn stores_write_only_their_size() {
    // st.b, st.h, st.w, st.q, st.d with [a4]0x20, then the word there and the next one
    let cases = [
        (0x20, 0x2322_2144, 0x2726_2524),
        (0x22, 0x2322_3344, 0x2726_2524),
        (0x24, 0x1122_3344, 0x2726_2524),
        (0x28, 0x2322_1122, 0x2726_2524),
        (0x25, 0x1122_3344, 0x5566_7788),
    ];
    for (op2, low, high) in cases {
        let (mut r, mut m) = (regs(), Memory::new());
        r.a[4] = BASE;
        r.d[6] = 0x1122_3344;
        r.d[7] = 0x5566_7788;
        run(bo(0x89, op2, 6, 4, 0x20), &mut r, &mut m).unwrap();
        assert_eq!((m.word(0x20), m.word(0x24)), (low, high), "{op2:x}");
    }
    let (mut r, mut m) = (regs(), Memory::new());
    r.a[4] = BASE;
    run(bo(0x89, 0x27, 6, 4, 8), &mut r, &mut m).unwrap();
    assert_eq!((m.word(8), m.word(12)), (0xA0A0_0006, 0xA0A0_0007));
    run(bo(0x89, 0x26, 13, 4, 8), &mut r, &mut m).unwrap();
    assert_eq!((m.word(8), m.word(12)), (0xA0A0_000D, 0xA0A0_0007));
}

#[test]
fn increments_use_the_right_address() {
    let mut m = Memory::new();
    let mut r = regs();
    r.a[4] = BASE + 0x40;
    run(bo(0x09, 0x04, 1, 4, -8), &mut r, &mut m).unwrap();
    assert_eq!((r.d[1], r.a[4]), (0x4342_4140, BASE + 0x38));
    run(bo(0x09, 0x14, 1, 4, -8), &mut r, &mut m).unwrap();
    assert_eq!((r.d[1], r.a[4]), (0x3332_3130, BASE + 0x30));
    run(bo(0x89, 0x16, 4, 4, 4), &mut r, &mut m).unwrap();
    // The stored value is the base before the increment.
    assert_eq!((m.word(0x34), r.a[4]), (BASE + 0x30, BASE + 0x34));
}

#[test]
fn short_forms_use_the_implicit_registers() {
    let mut m = Memory::new();
    let mut r = regs();
    r.a[3] = BASE + 0x10;
    r.a[10] = BASE;
    r.a[15] = BASE + 0x20;
    run(0x3544, &mut r, &mut m).unwrap(); // ld.w %d5,[%a3+]
    assert_eq!((r.d[5], r.a[3]), (0x1312_1110, BASE + 0x14));
    run(0x3584, &mut r, &mut m).unwrap(); // ld.h %d5,[%a3+]
    assert_eq!((r.d[5], r.a[3]), (0x1514, BASE + 0x16));
    run(0x3524, &mut r, &mut m).unwrap(); // st.b [%a3+],%d5
    assert_eq!((m.bytes[0x16], r.a[3]), (0x14, BASE + 0x17));
    run(0xA248, &mut r, &mut m).unwrap(); // ld.w %d2,[%a15]40
    assert_eq!(r.d[2], 0x4B4A_4948);
    run(0x3558, &mut r, &mut m).unwrap(); // ld.w %d15,[%sp]212
    assert_eq!(r.d[15], 0xD7D6_D5D4);
    run(0xA2EC, &mut r, &mut m).unwrap(); // st.a [%sp]8,%a15
    assert_eq!(m.word(8), BASE + 0x20);
}

#[test]
fn absolute_addresses_select_a_segment() {
    let (mut r, mut m) = (regs(), Memory::new());
    run(abs(0x85, 0, 1, BASE + 0xFC), &mut r, &mut m).unwrap();
    assert_eq!(r.d[1], 0xFFFE_FDFC);
    run(abs(0xC5, 0, 2, 0xF000_3FFF), &mut r, &mut m).unwrap(); // lea
    assert_eq!(r.a[2], 0xF000_3FFF);
    run(0xD4C9_A4C5, &mut r, &mut m).unwrap(); // lha %a4,0xa3d24000
    assert_eq!(r.a[4], 0xA3D2_4000);
}

#[test]
fn circular_index_wraps_in_both_directions() {
    // Index, step, next index in a buffer of 24 bytes. A step back adds the length only once.
    for (index, step, next) in [
        (0, 4, 4),
        (20, 4, 0),
        (16, 12, 4),
        (4, -8, 20),
        (0, -4, 20),
        (20, 32, 4),
        (4, -32, 0xFFFC),
    ] {
        let (mut r, mut m) = (paired(index, 24), Memory::new());
        run(bo(0x29, 0x14, 1, 2, step), &mut r, &mut m).unwrap();
        assert_eq!(r.d[1] & 0xFF, index, "{index} {step}");
        assert_eq!((r.a[2], r.a[3]), (BASE, 24 << 16 | next), "{index} {step}");
        assert_eq!(m.log, [(false, index, 4)]);
    }
}

#[test]
fn circular_data_straddles_the_end_in_half_words() {
    // ld.w at index 10 of 12 bytes: bytes 10, 11, 0, 1
    let (mut r, mut m) = (paired(10, 12), Memory::new());
    run(bo(0x29, 0x14, 1, 2, 4), &mut r, &mut m).unwrap();
    assert_eq!((r.d[1], r.a[3]), (0x0100_0B0A, 12 << 16 | 2));
    assert_eq!(m.log, [(false, 10, 2), (false, 0, 2)]);

    // ld.d at index 20 of 24 bytes: bytes 20 to 23, 0 to 3
    let (mut r, mut m) = (paired(20, 24), Memory::new());
    run(bo(0x29, 0x15, 4, 2, 8), &mut r, &mut m).unwrap();
    assert_eq!((r.d[4], r.d[5]), (0x1716_1514, 0x0302_0100));
    assert_eq!(r.a[3], 24 << 16 | 4);

    // st.d at index 18 of 24 bytes: six bytes at 18, two at 0
    let (mut r, mut m) = (paired(18, 24), Memory::new());
    (r.d[4], r.d[5]) = (0x4433_2211, 0x8877_6655);
    run(bo(0xA9, 0x15, 4, 2, 0), &mut r, &mut m).unwrap();
    assert_eq!(m.bytes[18..24], [0x11, 0x22, 0x33, 0x44, 0x55, 0x66]);
    assert_eq!(m.bytes[..3], [0x77, 0x88, 2]);
    assert_eq!(m.bytes[24], 24);

    // ld.da at index 20 of 24 bytes moves words
    let (mut r, mut m) = (paired(20, 24), Memory::new());
    run(bo(0x29, 0x17, 4, 2, 8), &mut r, &mut m).unwrap();
    assert_eq!((r.a[4], r.a[5]), (0x1716_1514, 0x0302_0100));
    assert_eq!(m.log, [(false, 20, 4), (false, 0, 4)]);
}

#[test]
fn a_trap_in_the_second_part_leaves_the_registers() {
    let (r, mut m) = (paired(22, 24), Memory::new());
    m.hole = 0..1;
    assert_eq!(trap(bo(0x29, 0x14, 1, 2, 4), &r, &mut m), FAULT);
    assert_eq!(m.log, [(false, 22, 2)]);
}

#[test]
fn an_empty_circular_buffer_is_unsupported() {
    let (r, mut m) = (paired(0, 0), Memory::new());
    let result = trap(bo(0x29, 0x14, 1, 2, 4), &r, &mut m);
    assert!(matches!(result, Trap::Unsupported(_)));
}

#[test]
fn bit_reverse_visits_a_table_in_fft_order() {
    // Eight half words. The modifier is half the table size in bytes, so the carry runs from
    // the top bit of the index downwards.
    let (mut r, mut m) = (paired(0, 8), Memory::new());
    let mut seen = Vec::new();
    for _ in 0..8 {
        run(bo(0x29, 0x02, 1, 2, 0), &mut r, &mut m).unwrap(); // ld.h %d1,[%a2+r]
        seen.push(r.d[1] & 0xFF);
    }
    assert_eq!(seen, [0, 8, 4, 12, 2, 10, 6, 14]);
    // The carry of the last step leaves the table through bit 0.
    assert_eq!((r.a[2], r.a[3]), (BASE, 8 << 16 | 1));
}

#[test]
fn atomic_operations() {
    let setup = || {
        let (mut r, mut m) = (regs(), Memory::new());
        r.a[4] = BASE;
        m.set_word(0x20, 0xAABB_CCDD);
        (r, m)
    };
    let (mut r, mut m) = setup();
    r.d[6] = 0x1122_3344;
    run(bo(0x49, 0x20, 6, 4, 0x20), &mut r, &mut m).unwrap(); // swap.w
    assert_eq!((m.word(0x20), r.d[6]), (0x1122_3344, 0xAABB_CCDD));

    let (mut r, mut m) = setup();
    (r.d[6], r.d[7]) = (0x1122_3344, 0x00FF_00F0);
    run(bo(0x49, 0x21, 6, 4, 0x20), &mut r, &mut m).unwrap(); // ldmst
    assert_eq!((m.word(0x20), r.d[6]), (0xAA22_CC4D, 0x1122_3344));

    let (mut r, mut m) = setup();
    (r.d[6], r.d[7]) = (0x1122_3344, 0x00FF_00F0);
    run(bo(0x49, 0x22, 6, 4, 0x20), &mut r, &mut m).unwrap(); // swapmsk.w
    assert_eq!((m.word(0x20), r.d[6]), (0xAA22_CC4D, 0xAABB_CCDD));
    assert_eq!(r.d[7], 0x00FF_00F0);

    for (expected, stored) in [(0xAABB_CCDD, 0x1122_3344), (0xAABB_CCDC, 0xAABB_CCDD)] {
        let (mut r, mut m) = setup();
        (r.d[6], r.d[7]) = (0x1122_3344, expected);
        run(bo(0x49, 0x23, 6, 4, 0x20), &mut r, &mut m).unwrap(); // cmpswap.w
        assert_eq!((m.word(0x20), r.d[6]), (stored, 0xAABB_CCDD));
        assert_eq!(r.d[7], expected);
    }

    // Post-increment, and a circular pointer.
    let (mut r, mut m) = setup();
    r.a[4] = BASE + 0x20;
    run(bo(0x49, 0x00, 6, 4, 4), &mut r, &mut m).unwrap();
    assert_eq!((r.d[6], r.a[4]), (0xAABB_CCDD, BASE + 0x24));
    let mut r = paired(0x20, 0x24);
    run(bo(0x69, 0x10, 6, 2, 4), &mut r, &mut m).unwrap();
    assert_eq!((m.word(0x20), r.a[3]), (0xD0D0_0006, 0x24 << 16));
}

#[test]
fn store_bit_changes_one_bit() {
    for byte in 0..4 {
        let (mut r, mut m) = (regs(), Memory::new());
        m.set_word(0x10, 0);
        m.set_word(0x14, 0xFFFF_FFFF);
        run(abs(0xD5, 0, 8 | 5, BASE + 0x10 + byte), &mut r, &mut m).unwrap();
        run(abs(0xD5, 0, 5, BASE + 0x14 + byte), &mut r, &mut m).unwrap();
        assert_eq!(m.word(0x10), 0x20 << (8 * byte));
        assert_eq!(m.word(0x14), !(0x20 << (8 * byte)));
    }
}

#[test]
fn contexts_move_sixteen_words() {
    let words =
        |m: &Memory, start: usize| -> Vec<u32> { (0..16).map(|i| m.word(start + i * 4)).collect() };
    let (a, d) = (|n: u32| 0xA0A0_0000 + n, |n: u32| 0xD0D0_0000 + n);
    let (mut r, mut m) = (regs(), Memory::new());
    r.pcxi = 0x0012_3456;
    r.a[4] = BASE;
    run(bo(0x49, 0x26, 0, 4, 64), &mut r, &mut m).unwrap(); // stlcx
    let lower = [
        [0x0012_3456, a(11), a(2), a(3)],
        [d(0), d(1), d(2), d(3)],
        [BASE, a(5), a(6), a(7)],
        [d(4), d(5), d(6), d(7)],
    ];
    assert_eq!(words(&m, 64), lower.as_flattened());

    run(bo(0x49, 0x27, 0, 4, 128), &mut r, &mut m).unwrap(); // stucx
    let upper = [
        [0x0012_3456, 0x0000_0A80, a(10), a(11)],
        [d(8), d(9), d(10), d(11)],
        [a(12), a(13), a(14), a(15)],
        [d(12), d(13), d(14), d(15)],
    ];
    assert_eq!(words(&m, 128), upper.as_flattened());

    // Loads restore the general registers, but not PCXI, PSW or, for the lower one, A11.
    let mut loaded = Regs::default();
    loaded.a[4] = BASE;
    loaded.psw = Psw(0x980);
    run(bo(0x49, 0x25, 0, 4, 128), &mut loaded, &mut m).unwrap(); // lducx
    assert_eq!((&loaded.a[10..], &loaded.d[8..]), (&r.a[10..], &r.d[8..]));
    loaded.a[11] = 0;
    run(bo(0x49, 0x24, 0, 4, 64), &mut loaded, &mut m).unwrap(); // ldlcx
    assert_eq!((&loaded.a[2..8], &loaded.d[..8]), (&r.a[2..8], &r.d[..8]));
    assert_eq!((loaded.a[11], loaded.pcxi), (0, 0));
    assert_eq!(loaded.psw, Psw(0x980));
    assert_eq!((loaded.a[0], loaded.a[1]), (0, 0));
}

#[test]
fn context_addresses_need_64_byte_alignment() {
    let (mut r, mut m) = (regs(), Memory::new());
    r.a[4] = BASE;
    for op2 in 0x24..0x28 {
        assert_eq!(trap(bo(0x49, op2, 0, 4, 32), &r, &mut m), Trap::ALN);
    }
    assert!(m.log.is_empty());
    m.hole = 100..101;
    assert_eq!(trap(bo(0x49, 0x24, 0, 4, 64), &r, &mut m), FAULT);
}

#[test]
fn address_arithmetic() {
    let rr = |op2: u32, a: u32, b: u32, c: u32, n: u32| {
        0x01 | a << 8 | b << 12 | n << 16 | op2 << 20 | c << 28
    };
    let mut m = Memory::new();
    let mut r = regs();
    r.a[4] = 0xFFFF_FFF0;
    r.a[5] = 0x20;
    r.d[6] = 0xFFFF_FFFF;
    run(rr(0x01, 4, 5, 7, 0), &mut r, &mut m).unwrap(); // add.a
    assert_eq!(r.a[7], 0x10);
    run(rr(0x02, 5, 4, 7, 0), &mut r, &mut m).unwrap(); // sub.a
    assert_eq!(r.a[7], 0x30);
    run(rr(0x60, 6, 5, 7, 3), &mut r, &mut m).unwrap(); // addsc.a %a7,%a5,%d6,3
    assert_eq!(r.a[7], 0x18);
    r.d[6] = 77; // byte 9, bit 5
    run(rr(0x62, 6, 5, 7, 0), &mut r, &mut m).unwrap(); // addsc.at
    assert_eq!(r.a[7], 0x28);
    r.d[6] = 0xFFFF_FFFF; // the last bit of the byte before
    run(rr(0x62, 6, 5, 7, 0), &mut r, &mut m).unwrap();
    assert_eq!(r.a[7], 0x1C);
    // eq.a, ne.a, lt.a, ge.a compare without sign
    for (op2, result) in [(0x40, 0), (0x41, 1), (0x42, 0), (0x43, 1)] {
        run(rr(op2, 4, 5, 1, 0), &mut r, &mut m).unwrap();
        assert_eq!(r.d[1], result, "{op2:x}");
    }
    run(rr(0x48, 4, 0, 1, 0), &mut r, &mut m).unwrap(); // eqz.a
    run(rr(0x49, 4, 0, 2, 0), &mut r, &mut m).unwrap(); // nez.a
    assert_eq!((r.d[1], r.d[2]), (0, 1));
    run(0x7630_5001, &mut r, &mut m).unwrap(); // mov.a %a7,%d5
    assert_eq!(r.a[7], 0xD0D0_0005);
    run(0x74C0_5001, &mut r, &mut m).unwrap(); // mov.d %d7,%a5
    assert_eq!(r.d[7], 0x20);
    run(0x7000_5001, &mut r, &mut m).unwrap(); // mov.aa %a7,%a5
    assert_eq!(r.a[7], 0x20);
    run(0x6800_7091, &mut r, &mut m).unwrap(); // movh.a %a6,0x8007
    assert_eq!(r.a[6], 0x8007_0000);
    run(0x6FFF_F611, &mut r, &mut m).unwrap(); // addih.a %a6,%a6,0xffff
    assert_eq!(r.a[6], 0x8006_0000);
}

#[test]
fn short_address_arithmetic() {
    let (mut r, mut m) = (regs(), Memory::new());
    r.a[10] = 0x200;
    r.d[15] = 3;
    run(0xA220, &mut r, &mut m).unwrap(); // sub.a %sp,162
    assert_eq!(r.a[10], 0x15E);
    run(0xA2B0, &mut r, &mut m).unwrap(); // add.a %a2,-6
    assert_eq!(r.a[2], 0xA09F_FFFC);
    run(0xA2A0, &mut r, &mut m).unwrap(); // mov.a %a2,10
    assert_eq!(r.a[2], 10);
    run(0x3230, &mut r, &mut m).unwrap(); // add.a %a2,%a3
    assert_eq!(r.a[2], 0xA0A0_000D);
    run(0x3290, &mut r, &mut m).unwrap(); // addsc.a %a2,%a3,%d15,2
    assert_eq!(r.a[2], 0xA0A0_000F);
}

#[test]
fn global_registers_need_gw() {
    let mut m = Memory::new();
    let mut r = regs();
    r.a[4] = BASE;
    for global in [0, 1, 8, 9] {
        r.a[global as usize] = BASE;
        let words = [
            bo(0x09, 0x26, global, 4, 0), // ld.a
            bo(0x09, 0x04, 1, global, 4), // ld.w with post-increment
            bo(0x89, 0x14, 1, global, 4), // st.w with pre-increment
            bo(0x49, 0x28, global, 4, 0), // lea
            bo(0x49, 0x00, 1, global, 4), // swap.w with post-increment
            0x91 | global << 28,          // movh.a
            0xA0 | global << 8,           // mov.a
            0x40 | global << 8 | 4 << 12, // mov.aa
        ];
        for word in words {
            assert_eq!(trap(word, &r, &mut m), Trap::GRWP, "{word:08x}");
            let mut permitted = r.clone();
            permitted.psw.set_gw(true);
            run(word, &mut permitted, &mut Memory::new()).unwrap();
        }
        // A plain base register is only read.
        let load = bo(0x09, 0x24, 1, global, 0);
        run(load, &mut r.clone(), &mut Memory::new()).unwrap();
    }
    // The circular update changes A1 or A9, and a pair load both registers.
    r.a[1] = 16 << 16;
    assert_eq!(trap(bo(0x29, 0x14, 1, 0, 4), &r, &mut m), Trap::GRWP);
    assert_eq!(trap(bo(0x09, 0x27, 8, 4, 0), &r, &mut m), Trap::GRWP);
    assert!(m.log.is_empty());
}

#[test]
fn odd_pairs_are_invalid_operands() {
    let (mut r, mut m) = (regs(), Memory::new());
    r.a[4] = BASE;
    let words = [
        bo(0x09, 0x25, 5, 4, 0), // ld.d
        bo(0x09, 0x27, 5, 4, 0), // ld.da
        bo(0x89, 0x25, 5, 4, 0), // st.d
        bo(0x89, 0x27, 5, 4, 0), // st.da
        bo(0x49, 0x21, 5, 4, 0), // ldmst
        bo(0x49, 0x22, 5, 4, 0), // swapmsk.w
        bo(0x49, 0x23, 5, 4, 0), // cmpswap.w
        bo(0x29, 0x14, 1, 5, 4), // ld.w circular
        bo(0x29, 0x04, 1, 5, 0), // ld.w bit-reverse
        bo(0xA9, 0x1C, 0, 5, 0), // cachea.w circular
    ];
    for word in words {
        assert_eq!(trap(word, &r, &mut m), Trap::OPD, "{word:08x}");
    }
    assert!(m.log.is_empty());
}

#[test]
fn a_trapping_access_keeps_the_pointer() {
    let (mut r, mut m) = (regs(), Memory::new());
    r.a[4] = BASE + 1;
    assert_eq!(trap(bo(0x09, 0x04, 1, 4, 4), &r, &mut m), Trap::ALN);
    assert_eq!(trap(bo(0x89, 0x14, 1, 4, 4), &r, &mut m), Trap::ALN);
    assert_eq!(trap(bo(0x49, 0x00, 1, 4, 4), &r, &mut m), Trap::ALN);
    r.a[4] = 0;
    assert_eq!(trap(0x4144, &r, &mut m), FAULT); // ld.w %d1,[%a4+]
}

#[test]
fn cache_operations_only_move_the_pointer() {
    let (mut r, mut m) = (regs(), Memory::new());
    r.a[4] = BASE;
    for code in 0xA..=0xF {
        let before = r.a[4];
        run(bo(0x89, code, 0, 4, 32), &mut r, &mut m).unwrap();
        run(bo(0x89, 0x20 | code, 0, 4, 32), &mut r, &mut m).unwrap();
        assert_eq!(r.a[4], before + 32);
    }
    assert!(m.log.is_empty());

    r.psw.set_io(1);
    run(bo(0x89, 0x2C, 0, 4, 0), &mut r, &mut m).unwrap(); // cachea.w
    run(bo(0x89, 0x2D, 0, 4, 0), &mut r, &mut m).unwrap(); // cachea.wi
    assert_eq!(trap(bo(0x89, 0x0E, 0, 4, 32), &r, &mut m), Trap::PRIV); // cachea.i
    assert_eq!(trap(bo(0x89, 0x0A, 0, 4, 32), &r, &mut m), Trap::PRIV); // cachei.i
    // Only the two invalidations without a write-back belong to the supervisor.
    for io in [0, 1] {
        r.psw.set_io(io);
        for code in [0x0B, 0x0F] {
            let before = r.a[4];
            run(bo(0x89, code, 0, 4, 32), &mut r, &mut m).unwrap(); // cachei.w, cachei.wi
            assert_eq!(r.a[4], before + 32);
        }
    }
}

#[test]
fn the_index_mode_is_unsupported() {
    let (r, mut m) = (paired(0, 16), Memory::new());
    for op2 in [0x20, 0x22] {
        let result = trap(bo(0x69, op2, 4, 2, 0), &r, &mut m);
        assert!(matches!(result, Trap::Unsupported(_)));
    }
}
