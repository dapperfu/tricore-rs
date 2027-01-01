//! Oscillator, PLLs and the clock control unit.
//!
//! The formulas are those of the iLLD frequency functions (`IfxScuCcu`), the PLL limits those of
//! the TC37x data sheet, table 3-36. The family manual is not available locally.
use crate::regs::{File, Write, field};
use crate::scu::offset::*;
use serde::{Deserialize, Serialize};
use sim_kernel::Rate;
use sim_periph::{Clock, Ctx, Effect, Token};
use std::collections::BTreeMap;

/// Backup clock. TC37x data sheet, table 3-24.
const BACKUP_HZ: u64 = 100_000_000;
const DCO_HZ: std::ops::RangeInclusive<u64> = 400_000_000..=800_000_000;

const US: u64 = 1_000_000;
/// The data sheet gives 4 to 100 us.
const LOCK_PS: u64 = 50 * US;
// The next four have no local source. They are shorter than the time-outs of the iLLD loops.
const OSC_START_PS: u64 = 300 * US;
const POWER_PS: u64 = 5 * US;
const DIVIDER_PS: u64 = US;
const UPDATE_PS: u64 = US / 5;

const OSC_TOKEN: u32 = 1;
const UPDATE_TOKEN: u32 = 2;
const POWER_TOKEN: u32 = 0x10;
const LOCK_TOKEN: u32 = 0x12;
const DIVIDER_TOKEN: u32 = 0x14;

const LOCK: u32 = 1 << 2;
const POWERED_DOWN: u32 = 1 << 1;
const PLLPWD: u32 = 1 << 16;
const RESLD: u32 = 1 << 18;
const LCK: u32 = 1 << 31;
const UP: u32 = 1 << 30;

/// Registers of one PLL.
struct Pll {
    con0: u32,
    stat: u32,
    /// Divider ready bits in `stat`.
    ready: u32,
    index: u32,
}
const PLLS: [Pll; 2] = [
    Pll {
        con0: SYSPLLCON0,
        stat: SYSPLLSTAT,
        ready: 1 << 5,
        index: 0,
    },
    Pll {
        con0: PERPLLCON0,
        stat: PERPLLSTAT,
        ready: 3 << 4,
        index: 1,
    },
];

/// Selections of EXTCON.SEL0 and SEL1. Zero and two are special, an empty entry gives no clock.
const EXTCLK0: [Option<Clock>; 15] = [
    None,
    Some(Clock::Source0),
    None,
    Some(Clock::Osc),
    Some(Clock::Back),
    Some(Clock::Source2),
    Some(Clock::Bbb),
    None,
    Some(Clock::Sri),
    Some(Clock::Spb),
    Some(Clock::Fsi),
    Some(Clock::Stm),
    Some(Clock::Gtm),
    None,
    Some(Clock::Fsi2),
];
const EXTCLK1: [Option<Clock>; 15] = [
    None,
    Some(Clock::Source0),
    None,
    None,
    Some(Clock::Back),
    Some(Clock::Can),
    Some(Clock::Adc),
    Some(Clock::Qspi),
    Some(Clock::Sri),
    Some(Clock::Spb),
    Some(Clock::I2c),
    Some(Clock::Msc),
    Some(Clock::Eray),
    Some(Clock::AsclinFast),
    Some(Clock::AsclinSlow),
];

/// Registers whose content takes effect after a handshake with the lock bit.
const SHADOWED: [u32; 4] = [CCUCON0, CCUCON1, CCUCON2, CCUCON5];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Clocks {
    osc_stable: bool,
    /// The effective content of the `SHADOWED` registers.
    applied: [u32; 4],
    rates: BTreeMap<Clock, Rate>,
}

/// Board and device facts that the clock tree depends on.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tree {
    pub crystal_hz: u64,
    pub cpus: u8,
    pub has_msc_i2c_geth: bool,
}

fn after(ps: u64, token: u32, ctx: &mut Ctx) {
    // A time past the end of the simulated range never comes, so the event is not needed.
    if let Ok(at) = ctx.now().after(ps) {
        ctx.schedule(at, Token(token));
    }
}

/// Divider values 7, 9, 11, 13 and 14 act as the next lower even divider.
fn even_divider(n: u32) -> u64 {
    match n {
        13 | 14 => 12,
        7 | 9 | 11 => u64::from(n) - 1,
        _ => u64::from(n),
    }
}

fn divide(rate: Option<Rate>, by: u64) -> Option<Rate> {
    rate?.divided_by(by)
}

impl Clocks {
    pub fn reset(&mut self, tree: Tree, f: &mut File, ctx: &mut Ctx) {
        for t in [OSC_TOKEN, UPDATE_TOKEN]
            .into_iter()
            .chain(POWER_TOKEN..DIVIDER_TOKEN + 2)
        {
            ctx.cancel(Token(t));
        }
        self.osc_stable = false;
        self.applied = SHADOWED.map(|r| f.get(r));
        for p in &PLLS {
            f.put(p.stat, POWERED_DOWN | p.ready);
        }
        self.start_oscillator(tree, f, ctx);
        self.rates.clear();
        for (clock, rate) in self.outputs(tree, f) {
            self.emit(clock, rate, ctx);
        }
    }

    pub fn spb(&self) -> Option<Rate> {
        self.rates.get(&Clock::Spb).copied()
    }
    /// The rates at EXTCLK0 and EXTCLK1.
    pub fn outputs_to_pads(&self) -> [Option<Rate>; 2] {
        [Clock::Reference1, Clock::Reference2].map(|c| self.rates.get(&c).copied())
    }

    /// Handles a write to a clock register. Returns false when the register belongs elsewhere.
    pub fn write(&mut self, w: &Write, tree: Tree, f: &mut File, ctx: &mut Ctx) -> bool {
        let off = w.reg.off;
        let old = f.get(off);
        match off {
            OSCCON => {
                f.put(off, w.merged);
                if field(old ^ w.merged, 5, 2) != 0 {
                    self.osc_stable = false;
                    self.start_oscillator(tree, f, ctx);
                    self.relock(f, tree, ctx);
                } else {
                    self.check_oscillator(tree, f);
                }
            }
            SYSPLLCON0 | PERPLLCON0 => {
                let p = &PLLS[usize::from(off == PERPLLCON0)];
                f.put(off, w.merged);
                let changed = old ^ w.merged;
                if changed & PLLPWD != 0 {
                    f.set_bits(p.stat, LOCK, 0);
                    ctx.cancel(Token(LOCK_TOKEN + p.index));
                    after(POWER_PS, POWER_TOKEN + p.index, ctx);
                } else if changed != 0 || w.data & RESLD != 0 {
                    self.start_lock(p, tree, f, ctx);
                }
                // INSEL of the system PLL selects the input of both.
                if off == SYSPLLCON0 && field(changed, 30, 2) != 0 {
                    self.start_lock(&PLLS[1], tree, f, ctx);
                }
            }
            SYSPLLCON1 | PERPLLCON1 => {
                let p = &PLLS[usize::from(off == PERPLLCON1)];
                f.put(off, w.merged);
                if old != w.merged {
                    f.set_bits(p.stat, p.ready, 0);
                    after(DIVIDER_PS, DIVIDER_TOKEN + p.index, ctx);
                }
            }
            CCUCON0 | CCUCON1 | CCUCON2 | CCUCON5 => {
                // The lock bit says that the register cannot be written now.
                if old & LCK != 0 {
                    return true;
                }
                f.put(off, w.merged);
                let handshake = matches!(off, CCUCON0 | CCUCON5);
                if (handshake && w.data & UP != 0) || (!handshake && old != w.merged) {
                    f.set_bits(off, LCK, LCK);
                    if handshake {
                        // One update request covers both registers.
                        f.set_bits(CCUCON0, LCK, LCK);
                        f.set_bits(CCUCON5, LCK, LCK);
                    }
                    after(UPDATE_PS, UPDATE_TOKEN, ctx);
                }
            }
            FDR | EXTCON => f.put(off, w.merged),
            _ if (CCUCON6..CCUCON6 + 4 * u32::from(tree.cpus)).contains(&off) => {
                f.put(off, w.merged);
            }
            _ => return false,
        }
        self.refresh(tree, f, ctx);
        true
    }

    /// Handles a timed event. Returns false when the token belongs elsewhere.
    pub fn event(&mut self, token: Token, tree: Tree, f: &mut File, ctx: &mut Ctx) -> bool {
        match token.0 {
            OSC_TOKEN => {
                self.osc_stable = true;
                self.check_oscillator(tree, f);
                self.relock(f, tree, ctx);
            }
            UPDATE_TOKEN => {
                for (applied, r) in self.applied.iter_mut().zip(SHADOWED) {
                    if f.get(r) & LCK != 0 {
                        f.set_bits(r, LCK, 0);
                        *applied = f.get(r);
                    }
                }
            }
            t => {
                let Some(p) = PLLS.iter().find(|p| {
                    [POWER_TOKEN, LOCK_TOKEN, DIVIDER_TOKEN].contains(&t.wrapping_sub(p.index))
                }) else {
                    return false;
                };
                match t - p.index {
                    POWER_TOKEN => {
                        let on = f.get(p.con0) & PLLPWD != 0;
                        f.set_bits(p.stat, POWERED_DOWN, if on { 0 } else { POWERED_DOWN });
                        self.start_lock(p, tree, f, ctx);
                    }
                    LOCK_TOKEN => f.set_bits(p.stat, LOCK, LOCK),
                    _ => f.set_bits(p.stat, p.ready, p.ready),
                }
            }
        }
        self.refresh(tree, f, ctx);
        true
    }

    fn start_oscillator(&mut self, tree: Tree, f: &mut File, ctx: &mut Ctx) {
        let runs = matches!(field(f.get(OSCCON), 5, 2), 0 | 2) && tree.crystal_hz != 0;
        if runs {
            after(OSC_START_PS, OSC_TOKEN, ctx);
        } else {
            ctx.cancel(Token(OSC_TOKEN));
        }
        self.check_oscillator(tree, f);
    }

    /// Updates PLLLV and PLLHV, which tell that the frequency is not too low or too high for
    /// OSCVAL. The tolerance of a fifth has no local source.
    fn check_oscillator(&self, tree: Tree, f: &mut File) {
        const PLLLV: u32 = 1 << 1;
        const PLLHV: u32 = 1 << 8;
        let nominal = u64::from(field(f.get(OSCCON), 16, 5) + 15) * 1_000_000;
        let high_enough = self.osc_stable && tree.crystal_hz * 5 >= nominal * 4;
        let low_enough = self.osc_stable && tree.crystal_hz * 5 <= nominal * 6;
        let bits = if high_enough { PLLLV } else { 0 } | if low_enough { PLLHV } else { 0 };
        f.set_bits(OSCCON, PLLLV | PLLHV, bits);
    }

    fn oscillator(&self, tree: Tree) -> Option<Rate> {
        Rate::hz(tree.crystal_hz).filter(|_| self.osc_stable)
    }

    fn relock(&self, f: &mut File, tree: Tree, ctx: &mut Ctx) {
        if field(f.get(SYSPLLCON0), 30, 2) == 1 {
            for p in &PLLS {
                self.start_lock(p, tree, f, ctx);
            }
        }
    }

    fn start_lock(&self, p: &Pll, tree: Tree, f: &mut File, ctx: &mut Ctx) {
        f.set_bits(p.stat, LOCK, 0);
        let powered = f.get(p.stat) & POWERED_DOWN == 0 && f.get(p.con0) & PLLPWD != 0;
        let in_range = self.dco(p, tree, f).is_some_and(|r| {
            let hz = r.numerator() / r.denominator();
            DCO_HZ.contains(&hz)
        });
        if powered && in_range {
            after(LOCK_PS, LOCK_TOKEN + p.index, ctx);
        } else {
            ctx.cancel(Token(LOCK_TOKEN + p.index));
        }
    }

    fn dco(&self, p: &Pll, tree: Tree, f: &File) -> Option<Rate> {
        let input = match field(f.get(SYSPLLCON0), 30, 2) {
            0 => Rate::hz(BACKUP_HZ),
            1 => self.oscillator(tree),
            _ => None,
        };
        let c = f.get(p.con0);
        input?.scale(
            u64::from(field(c, 9, 7)) + 1,
            u64::from(field(c, 24, 3)) + 1,
        )
    }

    /// The DCO clock of a PLL that is locked.
    fn locked(&self, p: &Pll, tree: Tree, f: &File) -> Option<Rate> {
        self.dco(p, tree, f).filter(|_| f.get(p.stat) & LOCK != 0)
    }

    fn outputs(&self, tree: Tree, f: &File) -> Vec<(Clock, Option<Rate>)> {
        let [c0, c1, c2, c5] = self.applied;
        let back = Rate::hz(BACKUP_HZ);
        let osc = self.oscillator(tree);
        let k = |con: u32, lo| u64::from(field(f.get(con), lo, 3)) + 1;

        let (source0, source1, source2, pll1) = if field(c0, 28, 2) == 1 {
            let per = self.locked(&PLLS[1], tree, f);
            let pll1 = divide(per, k(PERPLLCON1, 0));
            // K3 is followed by a divider of 1.6, or of 2 with DIVBY.
            let (m, d) = if f.get(PERPLLCON0) & 1 == 0 {
                (5, 8)
            } else {
                (1, 2)
            };
            let pll2 = per.and_then(|r| r.scale(m, d * k(PERPLLCON1, 8)));
            let halved = if c1 & 1 << 7 == 0 { 2 } else { 1 };
            let pll0 = divide(self.locked(&PLLS[0], tree, f), k(SYSPLLCON1, 0));
            (pll0, divide(pll1, halved), pll2, pll1)
        } else {
            (back, back, back, back)
        };

        let low_power = [0, 30, 60, 120, 240].get(field(c0, 12, 3) as usize);
        let bus = |div: u32| match low_power {
            Some(0) => divide(source0, even_divider(div)),
            Some(d) => divide(source0, *d),
            None => None,
        };
        let sri_div = field(c0, 8, 4);
        let sri = bus(sri_div);
        let spb = bus(field(c0, 16, 4)).filter(|_| field(c0, 16, 4) > 1);
        let flash = |lo| {
            let div = u64::from(field(c0, lo, 2));
            let div = if matches!(sri_div, 1 | 2) {
                div
            } else {
                div.min(1)
            };
            divide(sri, div)
        };
        let gtm = match field(c0, 4, 4) {
            1 => spb.and_then(|r| r.multiplied_by(2)),
            n => divide(source0, even_divider(n)),
        };
        let select = |sel: u32, one: Option<Rate>, two: Option<Rate>| match sel {
            1 => one,
            2 => two,
            _ => None,
        };
        let serial = |lo, sel| {
            let source = select(field(c1, sel, 2), source1, source2);
            divide(source, even_divider(field(c1, lo, 4)))
        };
        let with_dividers = |rate: Option<Rate>| rate.filter(|_| tree.has_msc_i2c_geth);
        let can = divide(source1, even_divider(field(c1, 0, 4)));
        let slow = divide(source1, even_divider(field(c2, 8, 4)));
        let fast = divide(source2, even_divider(field(c2, 0, 4)));
        let eray = divide(source1, 2).filter(|_| c2 & 1 << 25 != 0);
        let hspdm = pll1.filter(|_| c2 & 1 << 26 != 0);

        let mut out = vec![
            (Clock::Osc, osc),
            (Clock::Back, back),
            (Clock::Source0, source0),
            (Clock::Source1, source1),
            (Clock::Source2, source2),
            (Clock::Sri, sri),
            (Clock::Spb, spb),
            (Clock::Bbb, bus(field(c0, 20, 4))),
            (Clock::Fsi, flash(24)),
            (Clock::Fsi2, flash(26)),
            (Clock::Stm, divide(source0, even_divider(field(c0, 0, 4)))),
            (Clock::Gtm, gtm),
            (Clock::Can, select(field(c1, 4, 2), can, osc)),
            (Clock::AsclinFast, fast),
            (Clock::AsclinSlow, select(field(c2, 12, 2), slow, osc)),
            (Clock::Qspi, serial(24, 28)),
            (Clock::Adc, source1),
            (Clock::Msc, with_dividers(serial(16, 20))),
            (
                Clock::I2c,
                with_dividers(divide(source2, even_divider(field(c1, 8, 4)))),
            ),
            (Clock::Hspdm, hspdm),
            (Clock::Eray, eray),
            (
                Clock::Geth,
                with_dividers(divide(source0, even_divider(field(c5, 0, 4)))),
            ),
        ];
        out.extend((0..tree.cpus).map(|n| {
            let div = u64::from(field(f.get(CCUCON6 + 4 * u32::from(n)), 0, 6));
            (Clock::Cpu(n), sri.and_then(|r| r.scale(64 - div, 64)))
        }));
        let [first, second] = Self::external(f, &out, pll1);
        out.extend([(Clock::Reference1, first), (Clock::Reference2, second)]);
        out
    }

    /// The clocks at the pads EXTCLK0 and EXTCLK1, which choose among the other outputs.
    fn external(f: &File, out: &[(Clock, Option<Rate>)], pll1: Option<Rate>) -> [Option<Rate>; 2] {
        let rate = |clock| out.iter().find(|(c, _)| *c == clock).and_then(|(_, r)| *r);
        let spb = rate(Clock::Spb);
        let (con, fdr) = (f.get(EXTCON), f.get(FDR));
        let step = u64::from(field(fdr, 0, 10));
        // A flip-flop behind the fractional divider halves its rate and evens the duty cycle.
        let fractional = match field(fdr, 14, 2) {
            1 => divide(spb, 2 * (1024 - step)),
            2 => spb.and_then(|r| r.scale(step, 2048)),
            _ => None,
        };
        let first = match field(con, 2, 4) {
            0 => fractional,
            2 => pll1,
            n => EXTCLK0.get(n as usize).copied().flatten().and_then(rate),
        };
        let second = match field(con, 18, 4) {
            0 => divide(spb, u64::from(field(con, 24, 8)) + 1),
            2 => pll1,
            n => EXTCLK1.get(n as usize).copied().flatten().and_then(rate),
        };
        [
            first.filter(|_| con & 1 != 0),
            second.filter(|_| con & 1 << 16 != 0),
        ]
    }

    fn emit(&mut self, clock: Clock, rate: Option<Rate>, ctx: &mut Ctx) {
        match rate {
            Some(r) => self.rates.insert(clock, r),
            None => self.rates.remove(&clock),
        };
        ctx.push(Effect::ClockOutput { clock, rate });
    }

    fn refresh(&mut self, tree: Tree, f: &File, ctx: &mut Ctx) {
        let on_pll = field(self.applied[0], 28, 2) == 1;
        if on_pll && f.get(SYSPLLSTAT) & LOCK == 0 {
            // The frequency of an unlocked PLL is unknown, and a stopped CPU would only look stuck.
            ctx.unsupported("SCU: the system runs from a PLL that is not locked");
            return;
        }
        for (clock, rate) in self.outputs(tree, f) {
            if self.rates.get(&clock).copied() != rate {
                self.emit(clock, rate, ctx);
            }
        }
    }
}
