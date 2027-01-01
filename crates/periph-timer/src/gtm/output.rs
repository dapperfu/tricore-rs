//! One output channel of a TOM or an ATOM: counter, compare units and output register.
use super::cmu::CmuClock;
use crate::clock::NEVER;
use crate::regs::{bit, field};
use serde::{Deserialize, Serialize};

/// Flags of a channel in its interrupt registers.
pub const CCU0TC: u8 = 1;
pub const CCU1TC: u8 = 2;

/// Progress of a one-shot pulse.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
enum Shot {
    #[default]
    Idle,
    /// From the write of CN0 to the first wrap.
    Delay,
    Pulse,
}

/// What an edge did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    pub flags: u8,
    /// Own trigger TRIG_CCU0: the counter reached its period.
    pub trigger: bool,
    /// The clock source was loaded from CTRL.
    pub clock: bool,
}

/// Counting rules, as used for each clock edge:
///
/// - Up, `RST_CCU0` = 0: CN0 runs from 0 to CM0 - 1. The output is SL while CN0 < CM1. So CM1 = 0
///   gives 0 % and CM1 >= CM0 gives 100 %.
/// - Up, `RST_CCU0` = 1: the trigger of the channel before sets CN0 to 0. The output becomes SL
///   when CN0 reaches CM0, and the inverse when it reaches CM1. A value that CN0 does not reach
///   has no effect.
/// - Up and down: CN0 runs from 0 to CM0 - 1 and back. The output is SL while CN0 >= CM1.
///
/// Assumptions: These rules agree with all duty and period calculations of the iLLD drivers Pwm,
/// Tom/Atom Pwm, PwmHl and Timer. The family manual is not available locally. The delay of one
/// clock that the hardware adds for each channel of a trigger chain is not modeled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    pub ctrl: u32,
    pub sr: [u32; 2],
    pub cm: [u32; 2],
    cn: u32,
    /// Largest counter value: 16 bits in a TOM, 24 bits in an ATOM.
    max: u32,
    pub clock: CmuClock,
    down: bool,
    shot: Shot,
    pub enabled: bool,
    pub output_enabled: bool,
    /// The output register. It follows the inverse of SL while the channel is disabled.
    level: bool,
}

/// ACB0 of the immediate mode.
const ACB0: u32 = 4;
const SL: u32 = 11;
const RST_CCU0: u32 = 20;
const OSM_TRIG: u32 = 21;
const TRIGOUT: u32 = 24;
const OSM: u32 = 26;
const FREEZE: u32 = 31;

impl Output {
    pub fn new(atom: bool) -> Self {
        Output {
            ctrl: 0,
            sr: [0; 2],
            cm: [0; 2],
            cn: 0,
            max: if atom { 0xFF_FFFF } else { 0xFFFF },
            clock: if atom {
                CmuClock::Clk(0)
            } else {
                CmuClock::Fx(0)
            },
            down: false,
            shot: Shot::Idle,
            enabled: false,
            output_enabled: false,
            level: true,
        }
    }
    pub fn max(&self) -> u32 {
        self.max
    }
    pub fn counter(&self) -> u32 {
        self.cn
    }
    fn active(&self) -> bool {
        bit(self.ctrl, SL)
    }
    fn chained(&self) -> bool {
        bit(self.ctrl, RST_CCU0)
    }
    fn one_shot(&self) -> bool {
        bit(self.ctrl, OSM)
    }
    /// Update points of the up and down mode: bit 0 at zero, bit 1 at the peak.
    fn up_down(&self) -> u32 {
        field(self.ctrl, 18, 2)
    }
    /// Whether TRIG_x is the own trigger and not the one of the channel before.
    pub fn sources_trigger(&self) -> bool {
        bit(self.ctrl, TRIGOUT)
    }
    /// The level at the channel output.
    pub fn pin(&self) -> bool {
        if self.output_enabled {
            self.level
        } else {
            !self.active()
        }
    }
    /// ATOM mode SOMI, where software sets the output.
    fn immediate(&self) -> bool {
        self.max > 0xFFFF && field(self.ctrl, 0, 2) == 0
    }
    fn counting(&self) -> bool {
        self.enabled && !self.immediate() && (!self.one_shot() || self.shot != Shot::Idle)
    }
    /// The period is shorter than a counter can follow, so CN0 stays at 0.
    fn degenerate(&self) -> bool {
        !self.chained() && self.cm[0] <= 1
    }
    fn stale(&self) -> bool {
        self.cm != self.sr
    }

    /// Clock edges to the next one that does more than count. `update` says whether a period end
    /// loads the shadow registers.
    pub fn steps(&self, update: bool) -> u64 {
        if !self.counting() {
            return NEVER;
        }
        if self.degenerate() {
            return if self.stale() && update { 1 } else { NEVER };
        }
        let [period, compare] = self.cm;
        let ahead = |target: u32| match target.checked_sub(self.cn) {
            None | Some(0) => NEVER,
            Some(n) => u64::from(n),
        };
        if self.up_down() != 0 {
            return self.steps_up_down(period, compare, ahead);
        }
        let overflow = u64::from(self.max - self.cn.min(self.max)) + 1;
        if self.chained() {
            return overflow.min(ahead(period)).min(ahead(compare));
        }
        // A counter that is already past the period wraps with the next edge.
        let wrap = u64::from(period.saturating_sub(self.cn).max(1));
        wrap.min(if self.shot == Shot::Delay {
            NEVER
        } else {
            ahead(compare)
        })
    }
    fn steps_up_down(&self, period: u32, compare: u32, ahead: impl Fn(u32) -> u64) -> u64 {
        if self.down {
            let below = match compare.checked_sub(1) {
                Some(target) if target < self.cn => u64::from(self.cn - target),
                _ => NEVER,
            };
            return u64::from(self.cn.max(1)).min(below);
        }
        let peak = if self.chained() {
            // Without a trigger the counter stands at its largest value.
            ahead(self.max)
        } else {
            u64::from((period - 1).saturating_sub(self.cn).max(1))
        };
        peak.min(ahead(compare))
    }

    fn load(&mut self, outcome: &mut Outcome) {
        self.cm = self.sr;
        outcome.clock = true;
    }
    fn set(&mut self, active: bool) {
        self.level = active == self.active();
    }

    /// Advances by `edges`, at most `steps()`. `trigger` is TRIG of the channel before, in the
    /// same tick as the last edge.
    pub fn advance(&mut self, edges: u64, trigger: bool, update: bool) -> Outcome {
        let mut outcome = Outcome::default();
        let due = edges != 0 && edges == self.steps(update);
        let restart = trigger && self.enabled && self.up_down() == 0 && self.restarts();
        if restart {
            self.restart(update, &mut outcome);
        } else if !due {
            self.count(edges);
        } else if self.up_down() != 0 {
            self.arrive_up_down(edges, update, &mut outcome);
        } else {
            self.arrive_up(edges, update, &mut outcome);
        }
        if trigger && self.counting() && self.up_down() != 0 && self.chained() {
            self.down = true;
        }
        outcome
    }
    fn count(&mut self, edges: u64) {
        if !self.counting() || self.degenerate() {
            return;
        }
        let edges = edges.min(u64::from(self.max)) as u32;
        self.cn = if self.down {
            self.cn.saturating_sub(edges)
        } else {
            (self.cn + edges).min(self.max)
        };
    }
    /// Whether the trigger of the channel before sets CN0 to 0.
    fn restarts(&self) -> bool {
        if self.one_shot() {
            bit(self.ctrl, OSM_TRIG)
        } else {
            self.chained()
        }
    }
    fn restart(&mut self, update: bool, outcome: &mut Outcome) {
        if update {
            self.load(outcome);
        }
        self.cn = 0;
        if self.one_shot() {
            self.shot = Shot::Pulse;
        }
        self.at_zero(outcome);
    }
    /// The comparisons for a counter that just became 0 while counting up.
    fn at_zero(&mut self, outcome: &mut Outcome) {
        if !self.chained() || self.cm[0] == 0 {
            self.set(true);
            outcome.flags |= CCU0TC;
        }
        if self.cm[1] == 0 {
            self.set(false);
            outcome.flags |= CCU1TC;
        }
    }
    fn arrive_up(&mut self, edges: u64, update: bool, outcome: &mut Outcome) {
        if self.chained() {
            if self.cn == self.max {
                self.cn = 0;
                self.at_zero(outcome);
                return;
            }
            self.count(edges);
            if self.cn == self.cm[0] {
                self.set(true);
                outcome.flags |= CCU0TC;
            }
        } else if edges == u64::from(self.cm[0].saturating_sub(self.cn).max(1)) {
            outcome.trigger = true;
            if update {
                self.load(outcome);
            }
            self.cn = 0;
            match self.shot {
                Shot::Delay => self.shot = Shot::Pulse,
                Shot::Pulse if self.one_shot() => {
                    self.shot = Shot::Idle;
                    self.set(false);
                    outcome.flags |= CCU0TC;
                    return;
                }
                _ => {}
            }
            self.at_zero(outcome);
            return;
        } else {
            self.count(edges);
        }
        if self.cn == self.cm[1] {
            self.set(false);
            outcome.flags |= CCU1TC;
        }
    }
    fn arrive_up_down(&mut self, edges: u64, update: bool, outcome: &mut Outcome) {
        if self.degenerate() {
            self.load(outcome);
        } else if self.down {
            self.count(edges);
            if self.cn == 0 {
                self.down = false;
                if update && self.up_down() & 1 != 0 {
                    self.load(outcome);
                }
            }
        } else if !self.chained() && self.cn >= self.cm[0] - 1 {
            // The period became shorter than the counter: turn now.
            self.down = true;
            self.count(1);
        } else {
            self.count(edges);
        }
        if !self.chained() && !self.down && self.cn != 0 && self.cn + 1 >= self.cm[0] {
            self.down = true;
            outcome.trigger = true;
            outcome.flags |= CCU0TC;
            if update && self.up_down() & 2 != 0 {
                self.load(outcome);
            }
        }
        let active = self.cn >= self.cm[1];
        if active != (self.level == self.active()) {
            self.set(active);
            outcome.flags |= CCU1TC;
        }
    }

    /// Sets the output from the counter, where the output is a function of it. In the chained
    /// mode the output keeps its level until the next match.
    fn settle(&mut self) {
        if self.enabled && self.immediate() {
            self.set(bit(self.ctrl, ACB0));
            return;
        }
        if !self.counting() || self.shot == Shot::Delay {
            return;
        }
        if self.up_down() != 0 {
            self.set(self.cn >= self.cm[1]);
        } else if !self.chained() {
            self.set(self.cn < self.cm[1]);
        }
    }
    /// A forced update by the global control unit.
    pub fn force(&mut self, reset_counter: bool) -> Outcome {
        let mut outcome = Outcome::default();
        self.load(&mut outcome);
        if reset_counter {
            self.reset_counter();
        }
        self.settle();
        outcome
    }
    /// RSTCN0 of the global control unit.
    pub fn reset_counter(&mut self) {
        self.cn = 0;
        self.down = false;
        if self.counting() && self.chained() && self.up_down() == 0 {
            self.at_zero(&mut Outcome::default());
        }
        self.settle();
    }
    pub fn enable(&mut self, on: bool) {
        if on == self.enabled {
            return;
        }
        self.enabled = on;
        self.down = false;
        self.shot = Shot::Idle;
        if on {
            self.settle();
        } else {
            self.release();
        }
    }
    /// A disabled channel drives the inactive level, unless FREEZE holds the output.
    fn release(&mut self) {
        if !self.enabled && !bit(self.ctrl, FREEZE) {
            self.level = !self.active();
        }
    }
    pub fn write_counter(&mut self, value: u32) {
        self.cn = value & self.max;
        self.down = false;
        if self.enabled && self.one_shot() && !bit(self.ctrl, OSM_TRIG) {
            self.shot = Shot::Delay;
            self.set(false);
        }
        self.settle();
    }
    pub fn write_compare(&mut self, unit: usize, value: u32) {
        if let Some(cm) = self.cm.get_mut(unit) {
            *cm = value & self.max;
            self.settle();
        }
    }
    pub fn write_ctrl(&mut self, ctrl: u32) {
        self.ctrl = ctrl;
        if !self.one_shot() {
            self.shot = Shot::Idle;
        }
        self.release();
        if self.immediate() {
            self.settle();
        }
    }
}
