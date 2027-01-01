//! Transmission: characters, SPI words and the pieces of a LIN frame.

use super::*;
use crate::wave::{Pulses, Shift, line_order};

/// A frame on its way out.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Tx {
    pub time: Timeline,
    pub kind: Kind,
    /// The collision is reported already.
    pub collided: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) enum Kind {
    Character(Pulses),
    Header(Pulses),
    Response(Pulses),
    Spi(SpiFrame),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct SpiFrame {
    start: u64,
    shift: Shift,
    end: u64,
    stage: Stage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Stage {
    Select,
    Shift,
    Trail,
}

enum Step {
    Line(bool),
    Select,
    Clock(crate::wave::Edge),
    /// The last SPI bit is over.
    Received,
    End,
}

impl Tx {
    fn pulses(&self) -> Option<&Pulses> {
        match &self.kind {
            Kind::Character(p) | Kind::Header(p) | Kind::Response(p) => Some(p),
            Kind::Spi(_) => None,
        }
    }
    fn next(&self) -> Option<SimTime> {
        let tick = match &self.kind {
            Kind::Character(p) | Kind::Header(p) | Kind::Response(p) => p.next(),
            Kind::Spi(f) => match f.stage {
                Stage::Select => f.start,
                Stage::Shift => f.shift.next(),
                Stage::Trail => f.end,
            },
        };
        self.time.time(tick)
    }
    fn end(&self) -> u64 {
        match &self.kind {
            Kind::Spi(f) => f.end,
            Kind::Character(p) | Kind::Header(p) | Kind::Response(p) => p.end(),
        }
    }
    fn step(&mut self) -> Step {
        match &mut self.kind {
            Kind::Character(p) | Kind::Header(p) | Kind::Response(p) => {
                p.step().map_or(Step::End, Step::Line)
            }
            Kind::Spi(f) => match f.stage {
                Stage::Select => {
                    f.stage = Stage::Shift;
                    Step::Select
                }
                Stage::Shift => match f.shift.step() {
                    Some(edge) => Step::Clock(edge),
                    None => {
                        f.stage = Stage::Trail;
                        Step::Received
                    }
                },
                Stage::Trail => Step::End,
            },
        }
    }
}

impl Asclin {
    /// Starts a frame if something waits and nothing is sent.
    pub(super) fn kick(&mut self, ctx: &mut Ctx) {
        if self.st.tx.is_none() {
            self.arm(ctx);
            self.run_tx(ctx);
        }
    }

    fn arm(&mut self, ctx: &mut Ctx) {
        match self.mode() {
            Mode::Init => {}
            Mode::Asc => self.arm_character(ctx),
            Mode::Spi => self.arm_word(ctx),
            Mode::Lin => self.arm_lin(ctx),
        }
    }

    /// The clock runs and the configuration is usable.
    pub(super) fn ready_to_send(&self, ctx: &mut Ctx) -> bool {
        if self.ticks().is_none() {
            return false;
        }
        if let Some(what) = self.misconfigured() {
            ctx.unsupported(what);
            return false;
        }
        true
    }

    /// The first tick of a new frame: `gap` ticks after the last frame, or the next clock edge.
    pub(super) fn start_point(&self, gap: u64, now: SimTime) -> (Timeline, u64) {
        if let Some((time, free)) = &self.st.free
            && time.time(free + gap).is_some_and(|at| at >= now)
        {
            return (*time, free + gap);
        }
        (Timeline::new(self.source().align(now), self.ticks()), 0)
    }

    /// Takes the bytes of one element from the FIFO, if they are there and the outlet is open.
    pub(super) fn take(&mut self, bytes: usize, ctx: &mut Ctx) -> Option<u16> {
        let (con, before) = (self.st.r.txfifocon, self.st.tx_fifo.len());
        if con & OPEN == 0 || before < bytes {
            return None;
        }
        let data = self.st.tx_fifo.drain(..bytes).enumerate();
        let data = data.fold(0, |word, (i, b)| word | u16::from(b) << (8 * i));
        if Self::move_mode(con).refill_after_take(before, before - bytes, Self::level(con), DEPTH) {
            self.raise(TFL, ctx);
        }
        Some(data)
    }

    fn element_bytes(&self) -> usize {
        usize::from(self.data_bits().div_ceil(8))
    }
    fn element_waits(&self) -> bool {
        self.st.r.txfifocon & OPEN != 0 && self.st.tx_fifo.len() >= self.element_bytes()
    }

    fn clear_to_send(&self) -> bool {
        let r = &self.st.r;
        let selected = self.st.cts_in.get(field(r.iocr, 16, 2) as usize);
        let active = selected.and_then(|level| level.known()) == Some(r.iocr & RCPOL == 0);
        r.iocr & CTSEN == 0 || active
    }

    fn arm_character(&mut self, ctx: &mut Ctx) {
        if !self.element_waits() || !self.clear_to_send() || !self.ready_to_send(ctx) {
            return;
        }
        let (time, start) = self.start_point(self.idle_ticks(), ctx.now());
        let Some(data) = self.take(self.element_bytes(), ctx) else {
            return;
        };
        let format = self.character();
        let line = u128::from(format.encode(data));
        let pulses = Pulses::new(start, self.period(), line, format.len());
        self.start(time, Kind::Character(pulses));
    }

    fn arm_word(&mut self, ctx: &mut Ctx) {
        if !self.element_waits() || !self.ready_to_send(ctx) {
            return;
        }
        let (time, start) = self.start_point(self.idle_ticks(), ctx.now());
        let Some(data) = self.take(self.element_bytes(), ctx) else {
            return;
        };
        let (period, bits) = (self.period(), self.data_bits());
        let delay = |lsb| u64::from(field(self.st.r.framecon, lsb, 3)) * period;
        let base = start + delay(12);
        let data = line_order(u64::from(data), bits, self.framecon(MSB));
        let shift = Shift::new(base, period, period / 2, data, bits, true);
        let end = base + u64::from(bits) * period + delay(9);
        self.start(
            time,
            Kind::Spi(SpiFrame {
                start,
                shift,
                end,
                stage: Stage::Select,
            }),
        );
    }

    pub(super) fn start(&mut self, time: Timeline, kind: Kind) {
        self.st.tx = Some(Tx {
            time,
            kind,
            collided: false,
        });
    }

    /// Performs all steps that are due and schedules the next one.
    pub(super) fn run_tx(&mut self, ctx: &mut Ctx) {
        while let Some(tx) = &mut self.st.tx {
            match tx.next() {
                Some(at) if at <= ctx.now() => {}
                Some(at) => return ctx.schedule(at, T_TX),
                None => return,
            }
            match tx.step() {
                Step::Line(level) => {
                    self.set_tx(level, ctx);
                    self.watch_collision(ctx);
                }
                Step::Select => {
                    let (time, base) = (tx.time, tx_shift_base(tx));
                    self.st.rx = Some(Sampler::new(time, self.word_plan(base)));
                    self.set_slave_select(true, ctx);
                }
                Step::Clock(edge) => {
                    // The sample before this edge has to see the line before it.
                    self.settle_samples(ctx);
                    self.set_clock(edge.active, ctx);
                    if let Some(level) = edge.data {
                        self.set_tx(level, ctx);
                    }
                }
                Step::Received => {
                    self.settle_samples(ctx);
                    self.word_received(ctx);
                }
                Step::End => self.end_frame(ctx),
            }
        }
    }

    fn end_frame(&mut self, ctx: &mut Ctx) {
        let Some(tx) = self.st.tx.take() else { return };
        let end = tx.end();
        self.st.free = Some((tx.time, end));
        ctx.cancel(T_COLLISION);
        match tx.kind {
            Kind::Character(_) => self.raise(TC, ctx),
            Kind::Header(_) => self.header_sent(ctx),
            Kind::Response(_) => self.response_byte_sent(ctx),
            Kind::Spi(_) => self.raise(TC, ctx),
        }
        self.arm(ctx);
        let continues = self
            .st
            .tx
            .as_ref()
            .and_then(Tx::next)
            .is_some_and(|at| at <= ctx.now());
        if self.mode() == Mode::Spi && !continues {
            self.set_slave_select(false, ctx);
        }
    }

    pub(super) fn set_tx(&mut self, level: bool, ctx: &mut Ctx) {
        self.st.pins.set(PORT_TX, level, ctx);
        if self.st.r.iocr & LB != 0 {
            self.input_changed(ctx);
        }
    }
    fn set_clock(&mut self, active: bool, ctx: &mut Ctx) {
        let idle = self.st.r.iocr & CPOL != 0;
        self.st.pins.set(PORT_SCLK, active != idle, ctx);
    }
    fn set_slave_select(&mut self, active: bool, ctx: &mut Ctx) {
        let idle = self.st.r.iocr & SPOL != 0;
        self.st.pins.set(PORT_SLSO, active != idle, ctx);
    }
    /// Applies the idle levels while no frame runs.
    pub(super) fn idle_pins(&mut self, ctx: &mut Ctx) {
        if self.st.tx.is_none() {
            self.set_clock(false, ctx);
            self.set_slave_select(false, ctx);
        }
    }

    /// Compares the line with the sent bit at the next sample point.
    pub(super) fn watch_collision(&mut self, ctx: &mut Ctx) {
        let point = self.sample_point();
        if !self.framecon(CEN) {
            return;
        }
        let Some(tx) = &self.st.tx else { return };
        let Some(p) = tx.pulses().filter(|_| !tx.collided) else {
            return;
        };
        let now = tx.time.next(ctx.now());
        let passed = now.saturating_sub(p.base + point).div_ceil(p.period);
        if passed < u64::from(p.len)
            && let Some(at) = tx.time.time(p.base + passed * p.period + point)
        {
            ctx.schedule(at, T_COLLISION);
        }
    }
    pub(super) fn check_collision(&mut self, ctx: &mut Ctx) {
        let Some(tx) = &mut self.st.tx else { return };
        if tx.collided || self.st.line == self.st.pins.level(PORT_TX) {
            return;
        }
        tx.collided = true;
        self.raise(CE, ctx);
        if self.mode() == Mode::Lin {
            ctx.cancel(T_TX);
            self.st.tx = None;
            self.abort_lin();
            self.set_tx(true, ctx);
        }
    }
}

fn tx_shift_base(tx: &Tx) -> u64 {
    match &tx.kind {
        Kind::Spi(f) => f.shift.base,
        _ => 0,
    }
}
