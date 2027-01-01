//! Result registers.
mod common;
use common::*;

/// Converts `codes` on channel 1 into result register `register`, without reading.
fn feed(b: &mut Bench, register: u32, codes: &[i64]) {
    b.b(g(0, chctr(1)), 16, 4, register);
    for &code in codes {
        // The middle of the step that gives `code`.
        b.volts("G0CH1", (2 * code + 1) * 5_000_000 / 8192);
        b.w(g(0, qinr(0)), 1);
        b.run(US);
    }
}
fn value(b: &mut Bench, register: u32) -> u32 {
    b.r(g(0, resd(register))) & 0xFFFF
}

#[test]
fn reading_res_clears_vf_and_resd_does_not() {
    let mut b = Bench::running(&[0]);
    feed(&mut b, 4, &[100]);
    assert_eq!(b.r(g(0, VFR)), 1 << 4);
    assert_ne!(b.r(g(0, resd(4))) & VF, 0);
    assert_ne!(b.r(g(0, res(4))) & VF, 0);
    assert_eq!(b.r(g(0, res(4))), 100 | 1 << 20);
    feed(&mut b, 4, &[101]);
    b.w(g(0, VFR), 1 << 4);
    assert_eq!(b.r(g(0, res(4))) & VF, 0);
}

#[test]
fn accumulation_counts_down_and_raises_one_event() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, rcr(3)), 3 << 16 | 1 << 31);
    feed(&mut b, 3, &[10]);
    assert_eq!(b.r(g(0, resd(3))) & 0x800F_FFFF, 3 << 16 | 10);
    feed(&mut b, 3, &[20, 30]);
    assert!(b.taken().is_empty());
    feed(&mut b, 3, &[40]);
    assert_eq!(b.r(g(0, resd(3))) & 0x800F_FFFF, VF | 100);
    assert_eq!(b.taken(), ["G0SR0"]);
    // Sixteen full-scale values still fit.
    b.w(g(0, rcr(5)), 15 << 16);
    feed(&mut b, 5, &[4095; 16]);
    assert_eq!(b.r(g(0, resd(5))) & 0x800F_FFFF, VF | 65_520);
}

#[test]
fn fir_and_iir_filters() {
    let mut b = Bench::running(&[0]);
    // DRCTR 10: y = x + 2 x1 + x2.
    b.w(g(0, rcr(2)), 1 << 20 | 10 << 16);
    for (x, y) in [(100, 100), (200, 400), (300, 800), (0, 800)] {
        feed(&mut b, 2, &[x]);
        assert_eq!(value(&mut b, 2), y);
    }
    // DRCTR 14: y = 2 x + y1 / 2.
    b.w(g(0, rcr(6)), 1 << 20 | 14 << 16);
    for (x, y) in [(100, 200), (100, 300), (100, 350), (0, 175), (0, 87)] {
        feed(&mut b, 6, &[x]);
        assert_eq!(value(&mut b, 6), y);
    }
}

#[test]
fn difference_to_register_0() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, res(0)), 1000);
    b.w(g(0, rcr(2)), 2 << 20);
    feed(&mut b, 2, &[1500]);
    assert_eq!(value(&mut b, 2), 500);
    feed(&mut b, 2, &[900]);
    assert_eq!(value(&mut b, 2), 0xFF9C);
}

#[test]
fn maximum_and_minimum() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, rcr(2)), 2 << 25);
    b.w(g(0, rcr(3)), 3 << 25);
    feed(&mut b, 2, &[500, 700, 600]);
    feed(&mut b, 3, &[500, 300, 600]);
    assert_eq!((value(&mut b, 2), value(&mut b, 3)), (700, 300));
}

#[test]
fn fifo_keeps_order_over_four_stages() {
    let mut b = Bench::running(&[0]);
    for stage in 4..7 {
        b.w(g(0, rcr(stage)), 1 << 25);
    }
    b.b(g(0, rcr(4)), 31, 1, 1);
    // Wait-for-read protects the input stage.
    b.w(g(0, rcr(7)), 1 << 24);
    feed(&mut b, 7, &[1, 2, 3, 4]);
    assert_eq!(b.r(g(0, VFR)), 0xF0);
    assert_eq!(b.taken(), ["G0SR0"]);
    b.w(g(0, qinr(0)), 1);
    b.run(US);
    for expected in [1, 2, 3, 4, 4] {
        assert_eq!(b.result(0, 4) & 0xFFFF, expected);
    }
    assert_eq!(b.r(g(0, res(4))) & VF, 0);
    assert_eq!(b.taken().len(), 4);
}

#[test]
fn wait_for_read_holds_the_next_conversion() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, rcr(1)), 1 << 24);
    feed(&mut b, 1, &[11]);
    feed(&mut b, 1, &[22]);
    assert_eq!(value(&mut b, 1), 11);
    assert_ne!(b.r(g(0, q0r(0))) & 1 << 8, 0, "the request waits");
    assert_eq!(b.r(g(0, res(1))) & 0xFFFF, 11);
    assert_eq!(b.result(0, 1) & 0xFFFF, 22);
}

#[test]
fn source_specific_result_register() {
    let mut b = Bench::running(&[0]);
    b.w(g(0, qctrl(0)), 9);
    feed(&mut b, 1, &[77]);
    assert_eq!(b.r(g(0, VFR)), 1 << 9);
}

#[test]
fn global_result_register_names_the_group() {
    let mut b = Bench::running(&[0, 3]);
    b.w(0x280, 1 << 31);
    // Global event to line 2 of common group 1.
    b.w(0x140, 6 << 16);
    b.b(g(3, chctr(5)), 20, 1, 1);
    b.volts("G3CH5", 2_500_000);
    b.w(g(3, qinr(2)), 5);
    b.run(US);
    assert_eq!(b.r(0x380), VF | 2 << 28 | 5 << 20 | 3 << 16 | 2048);
    assert_eq!(b.taken(), ["C1SR2"]);
    assert_eq!(b.r(0xE0), 1 << 8);
    b.w(0xE0, 1 << 24);
    assert_eq!(b.r(0xE0), 0);
    assert_ne!(b.r(0x300) & VF, 0);
    assert_eq!(b.r(0x300) & VF, 0);
}
