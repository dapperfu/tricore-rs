//! System timer. The clock is 100 MHz, so one tick is 10 ns.
mod common;
use common::*;
use periph_system::Device;
use periph_system::signal::stm_source;
use sim_kernel::{Rate, SimTime};
use sim_periph::{Clock, Ctx, Effect, Peripheral, ResetKind, Token};
use tricore_memory::Width;

const TICK: u64 = 10_000;
const TIM0: u32 = 0x10;
const CAP: u32 = 0x2C;
const CMP0: u32 = 0x30;
const CMP1: u32 = 0x34;
const CMCON: u32 = 0x38;
const ICR: u32 = 0x3C;
const ISCR: u32 = 0x40;

/// A timer alone, driven tick by tick.
struct Lab {
    stm: periph_system::Stm,
    tick: u64,
    due: [Option<SimTime>; 2],
    lines: Vec<(u64, u16)>,
}
impl Lab {
    fn new() -> Self {
        let mut l = Lab {
            stm: periph_system::Stm::new(),
            tick: 0,
            due: [None; 2],
            lines: vec![],
        };
        l.call(|s, c| {
            s.clock_changed(Clock::Stm, Rate::hz(100_000_000), c);
            s.reset(ResetKind::PowerOn, c);
        });
        l
    }
    fn call<R>(&mut self, f: impl FnOnce(&mut periph_system::Stm, &mut Ctx) -> R) -> R {
        let mut ctx = Ctx::new(SimTime(self.tick * TICK));
        let r = f(&mut self.stm, &mut ctx);
        for e in ctx.into_effects() {
            match e {
                Effect::Schedule { at, token } => self.due[token.0 as usize] = Some(at),
                Effect::Cancel { token } => self.due[token.0 as usize] = None,
                Effect::Service { line } => self.lines.push((self.tick, line.0)),
                _ => {}
            }
        }
        r
    }
    fn wr(&mut self, off: u32, data: u32) {
        self.call(|s, c| s.write(off, Width::Word, data, c))
            .unwrap();
    }
    fn rd(&mut self, off: u32) -> u32 {
        self.call(|s, c| s.read(off, Width::Word, c)).unwrap()
    }
    fn run_to(&mut self, tick: u64) {
        while let Some((n, at)) = (0..2)
            .filter_map(|n| Some((n, self.due[n]?)))
            .min_by_key(|x| x.1)
            && at.as_ps() <= tick * TICK
        {
            assert_eq!(at.as_ps() % TICK, 0, "events are on clock edges");
            self.tick = at.as_ps() / TICK;
            self.due[n] = None;
            self.call(|s, c| s.event(Token(n as u32), c));
        }
        self.tick = tick;
    }
}

#[test]
fn timer_registers_show_shifted_parts_and_capture() {
    let mut l = Lab::new();
    let t = 0x0012_3456_789A_BCDE_u64 / 16;
    l.run_to(t);
    for (off, shift) in [
        (0x10, 0),
        (0x14, 4),
        (0x18, 8),
        (0x1C, 12),
        (0x20, 16),
        (0x24, 20),
        (0x28, 32),
    ] {
        assert_eq!(l.rd(off), (t >> shift) as u32, "{off:#x}");
    }
    l.rd(TIM0);
    l.run_to(t + (1 << 33));
    assert_eq!(l.rd(CAP), (t >> 32) as u32);
}

#[test]
fn full_width_compare_hits_the_exact_tick() {
    let mut l = Lab::new();
    l.wr(CMCON, 31);
    l.run_to(5);
    l.wr(CMP0, 1000);
    l.wr(ISCR, 1);
    l.wr(ICR, 1);
    l.run_to(999);
    assert_eq!((l.rd(ICR) & 2, l.lines.len()), (0, 0));
    l.run_to(1000);
    assert_eq!(l.rd(ICR) & 2, 2);
    // The same low half returns 2^32 ticks later, although nobody cleared the flag.
    l.run_to((1 << 32) + 1000);
    assert_eq!(l.lines, [(1000, 0), ((1 << 32) + 1000, 0)]);
}

#[test]
fn size_and_start_select_the_compared_bits() {
    let mut l = Lab::new();
    // CMP1: 4 bits from bit 8 on, output 1. A match starts when bits 11..8 become 5.
    l.wr(CMCON, (3 | 8 << 8) << 16);
    l.wr(CMP1, 0xFFF5);
    l.wr(ICR, 1 << 4 | 1 << 6);
    l.run_to(0x2600);
    assert_eq!(l.lines, [(0x500, 1), (0x1500, 1), (0x2500, 1)]);
}

#[test]
fn enabling_with_the_flag_set_requests_at_once() {
    let mut l = Lab::new();
    l.wr(CMCON, 31);
    l.run_to(10);
    l.wr(CMP0, 20);
    l.run_to(30);
    assert!(l.lines.is_empty());
    l.wr(ICR, 1);
    assert_eq!(l.lines, [(30, 0)]);
    // ISCR sets and clears the flag by software.
    // CMP1 matches with its reset values and has its flag in bit 5.
    l.wr(ISCR, 1);
    assert_eq!(l.rd(ICR), 0x21);
    l.wr(ISCR, 2);
    assert_eq!(l.rd(ICR), 0x23);
    assert_eq!(l.lines, [(30, 0), (30, 0)]);
}

/// `IfxStm_initCompare` as in the iLLD blinky, then an interrupt routine that only calls
/// `IfxStm_increaseCompare`.
#[test]
fn init_compare_gives_a_periodic_interrupt() {
    let mut b = Board::new(Device::tc37x());
    b.ccu_init(3);
    b.services(Stm(0));
    let (ticks, offset) = (50_000, 0);
    let icr = b.rd(Stm(0), ICR);
    let cmcon = b.rd(Stm(0), CMCON);
    b.wr(Stm(0), ICR, icr & !4);
    b.wr(Stm(0), CMCON, cmcon & !0x1F1F | 31 | offset << 8);
    let now = b.rd(Stm(0), TIM0);
    b.rd(Stm(0), CAP);
    b.wr(Stm(0), CMP0, now);
    b.wr(Stm(0), ISCR, 1);
    b.field(Stm(0), ICR, 0, 1, 1);
    let now = b.rd(Stm(0), TIM0);
    b.rd(Stm(0), CAP);
    b.wr(Stm(0), CMP0, now + ticks);
    assert!(b.services(Stm(0)).is_empty());
    for _ in 0..5 {
        b.advance(us(500));
        assert_eq!(b.services(Stm(0)), [0]);
        let pulse = [(stm_source::STMIR0, true), (stm_source::STMIR0, false)];
        assert_eq!(b.triggers(Stm(0)), pulse);
        let cmp = b.rd(Stm(0), CMP0);
        b.wr(Stm(0), CMP0, cmp + ticks);
    }
}

#[test]
fn a_disabled_compare_needs_no_repeated_events() {
    let mut b = Board::new(Device::tc37x());
    b.advance(us(1));
    let mut idle = Lab::new();
    idle.run_to(100);
    assert_eq!(idle.rd(ICR), 0x22, "the reset values match");
    assert_eq!(idle.due, [None, None]);
}

/// `IfxStm_resetModule`
#[test]
fn kernel_reset_restarts_the_module() {
    let mut b = Board::new(Device::tc37x());
    b.ccu_init(3);
    b.wr(Stm(1), CMCON, 0x1F);
    b.clear_endinit(wdtcpu(0), 0x3C);
    b.field(Stm(1), 0xF4, 0, 1, 1);
    b.field(Stm(1), 0xF0, 0, 1, 1);
    b.poll(10, |b| b.rd(Stm(1), 0xF4) & 2 != 0);
    assert!(b.rd(Stm(1), TIM0) < 100);
    assert_eq!(b.rd(Stm(1), CMCON), 0);
    b.wr(Stm(1), 0xEC, 1);
    assert_eq!(b.rd(Stm(1), 0xF4), 0);
}

#[test]
fn application_reset_spares_a_protected_timer() {
    let mut b = Board::new(Device::tc37x());
    b.wr(Scu, 0x5C, 1 << 1);
    b.advance(us(100));
    b.reset(ResetKind::Application);
    // 100 us at 33.3 MHz are about 3333 ticks.
    assert!(b.rd(Stm(1), TIM0) > 3300);
    assert!(b.rd(Stm(0), TIM0) < 10);
}

#[test]
fn suspend_and_disable_stop_the_count() {
    let mut l = Lab::new();
    l.wr(0xE8, 2 << 24);
    assert_eq!(l.rd(0xE8), 0, "SUS needs SUS_P");
    l.wr(0xE8, 2 << 24 | 1 << 28);
    l.run_to(100);
    l.call(|s, c| s.freeze(true, c));
    l.run_to(200);
    assert_eq!(l.rd(TIM0), 100);
    l.call(|s, c| s.freeze(false, c));
    l.run_to(250);
    assert_eq!(l.rd(TIM0), 150);
    l.wr(0, 1);
    assert_eq!(l.rd(0), 3, "DISS follows DISR");
    l.run_to(300);
    assert_eq!(l.rd(TIM0), 150);
}
