//! The conditions and bits that the master puts on the two lines.

use super::*;

/// What takes one turn of the clock line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Symbol {
    Start,
    Restart,
    Stop,
    /// The data line is released for a one and for everything that the device sends.
    Bit(bool),
}

/// What happens next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Step {
    /// A start condition needs two free lines.
    Free,
    /// The data line changes while the clock is low.
    Setup,
    Rise,
    /// The clock has been released. A device may still hold it.
    High,
    Sample,
    /// The data line changes while the clock is high.
    Turn,
    Fall,
    /// The bus is free after a stop condition.
    Gap,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Bus {
    turn: Option<(Symbol, Step)>,
    /// The tick of the next step. `None` while the lines decide.
    due: Option<u64>,
    /// Between a start and a stop condition of this master. The clock is low when no turn runs.
    pub owned: bool,
    sampled: bool,
}

impl Bus {
    pub fn busy(&self) -> bool {
        self.turn.is_some()
    }
}

/// Lengths in ticks of the divided clock.
struct Periods {
    low: u64,
    high: u64,
}

impl I2c {
    /// The formula is that of `IfxI2c_getBaudrate`.
    fn periods(&self) -> Option<Periods> {
        let (dec, inc) = (field(self.st.r.fdiv, 0, 11), field(self.st.r.fdiv, 16, 8));
        let period = u64::from((2 * dec).checked_div(inc)?) + 3;
        let high = period / 2;
        Some(Periods {
            low: period - high,
            high,
        })
    }
    pub(super) fn scl(&self) -> bool {
        self.line(PORT_SCLA)
    }
    pub(super) fn sda(&self) -> bool {
        self.line(PORT_SDAA)
    }
    fn line(&self, first: Port) -> bool {
        let bit = u32::from(first.0 - PORT_SCLA.0) + self.st.r.pisel;
        self.st.inputs >> bit & 1 != 0
    }

    pub(super) fn begin(&mut self, symbol: Symbol, ctx: &mut Ctx) {
        let Some(periods) = self.periods() else {
            return ctx.unsupported("I2C transfer without a baud rate in FDIVCFG");
        };
        if symbol == Symbol::Start {
            self.st.bus.turn = Some((symbol, Step::Free));
            self.st.bus.due = None;
            self.follow(ctx);
        } else {
            self.plan(symbol, Step::Setup, periods.low / 2, ctx);
        }
    }

    fn plan(&mut self, symbol: Symbol, step: Step, ticks: u64, ctx: &mut Ctx) {
        self.st.bus.turn = Some((symbol, step));
        self.st.bus.due = Some(self.st.time.next(ctx.now()) + ticks);
        self.reschedule(ctx);
    }
    /// Sets the event to the next step under the clock as it is now.
    pub(super) fn reschedule(&mut self, ctx: &mut Ctx) {
        match self.st.bus.due.and_then(|tick| self.st.time.time(tick)) {
            Some(at) => ctx.schedule(at.max(ctx.now()), T_BUS),
            None => ctx.cancel(T_BUS),
        }
    }

    /// An input changed. Only two steps wait for one.
    pub(super) fn follow(&mut self, ctx: &mut Ctx) {
        match self.st.bus.turn {
            Some((_, Step::Free)) if self.scl() && self.sda() => self.step(ctx),
            Some((_, Step::High)) if self.scl() => self.step(ctx),
            _ => {}
        }
    }
    /// The event of the next step.
    pub(super) fn step_due(&mut self, ctx: &mut Ctx) {
        let now = self.st.time.tick(ctx.now());
        if self.st.bus.due.is_some_and(|tick| tick <= now) {
            self.step(ctx);
        }
    }

    fn step(&mut self, ctx: &mut Ctx) {
        let (Some((symbol, step)), Some(p)) = (self.st.bus.turn, self.periods()) else {
            return;
        };
        match step {
            Step::Free => {
                self.st.bus.owned = true;
                self.plan(symbol, Step::Fall, p.high, ctx);
                self.st.pins.set(PORT_SDA, false, ctx);
            }
            Step::Setup => {
                let level = match symbol {
                    Symbol::Bit(level) => level,
                    Symbol::Stop => false,
                    Symbol::Start | Symbol::Restart => true,
                };
                self.plan(symbol, Step::Rise, p.low - p.low / 2, ctx);
                self.st.pins.set(PORT_SDA, level, ctx);
            }
            Step::Rise => {
                // The input reports the edge. This tick is for an input that is high already.
                self.plan(symbol, Step::High, 1, ctx);
                self.st.pins.set(PORT_SCL, true, ctx);
            }
            Step::High if !self.scl() => self.st.bus.due = None,
            Step::High => match symbol {
                Symbol::Bit(_) => self.plan(symbol, Step::Sample, p.high / 2, ctx),
                // Another master or a defect holds the line.
                Symbol::Restart if !self.sda() => self.lose(ctx),
                _ => self.plan(symbol, Step::Turn, p.high, ctx),
            },
            Step::Sample => {
                self.st.bus.sampled = self.sda();
                self.plan(symbol, Step::Fall, p.high - p.high / 2, ctx);
            }
            Step::Turn if symbol == Symbol::Stop => {
                self.plan(symbol, Step::Gap, p.low, ctx);
                self.st.pins.set(PORT_SDA, true, ctx);
            }
            Step::Turn => {
                self.plan(symbol, Step::Fall, p.high, ctx);
                self.st.pins.set(PORT_SDA, false, ctx);
            }
            Step::Fall | Step::Gap => {
                self.st.bus.turn = None;
                self.st.bus.due = None;
                if step == Step::Fall {
                    self.st.pins.set(PORT_SCL, false, ctx);
                } else {
                    self.st.bus.owned = false;
                }
                self.turn_done(symbol, self.st.bus.sampled, ctx);
            }
        }
    }
}
