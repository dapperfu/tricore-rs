//! Reception: the input path, characters and SPI words.

use super::*;
use crate::sampler::Plan;
use crate::wave::line_order;

impl Asclin {
    /// The selected input before the glitch filter.
    pub(super) fn raw_line(&self) -> bool {
        if self.st.r.iocr & LB != 0 {
            self.st.pins.level(PORT_TX)
        } else {
            self.st.rx_in >> field(self.st.r.iocr, 0, 3) & 1 != 0
        }
    }

    pub(super) fn input_changed(&mut self, ctx: &mut Ctx) {
        let raw = self.raw_line();
        let depth = u64::from(field(self.st.r.iocr, 4, 6));
        let clock = self
            .source_rate()
            .and_then(|r| r.divided_by(self.prescaler()));
        if depth == 0 || clock.is_none() {
            return self.set_line(raw, ctx);
        }
        if raw == self.st.line {
            ctx.cancel(T_FILTER);
        } else if let Some(at) = Timeline::new(ctx.now(), clock).time(depth) {
            ctx.schedule(at, T_FILTER);
        }
    }

    /// The filtered input has this level from now on.
    pub(super) fn set_line(&mut self, level: bool, ctx: &mut Ctx) {
        if level == self.st.line {
            return;
        }
        self.settle_samples(ctx);
        self.st.line = level;
        if self.mode() == Mode::Init {
            return;
        }
        self.raise(if level { RED } else { FED }, ctx);
        match self.mode() {
            Mode::Asc if !level && self.st.rx.is_none() => self.begin_character(ctx),
            Mode::Lin => self.lin_edge(level, ctx),
            _ => {}
        }
        if self.st.pins.level(PORT_TX) != level {
            self.watch_collision(ctx);
        }
    }

    fn plan(&self, base: u64, bits: u8) -> Plan {
        Plan {
            base,
            period: self.period(),
            point: self.sample_point(),
            bits,
            median: self.st.r.bitcon & SM != 0,
        }
    }
    pub(super) fn word_plan(&self, base: u64) -> Plan {
        self.plan(base, self.data_bits())
    }

    /// A falling edge may be a start bit.
    pub(super) fn begin_character(&mut self, ctx: &mut Ctx) {
        let rate = self.ticks();
        if rate.is_none() {
            return;
        }
        if let Some(what) = self.misconfigured() {
            return ctx.unsupported(what);
        }
        let plan = self.plan(0, self.character().len());
        self.st.rx = Some(Sampler::new(Timeline::new(ctx.now(), rate), plan));
        self.schedule_rx(ctx);
    }
    pub(super) fn schedule_rx(&self, ctx: &mut Ctx) {
        // The steps of an SPI word settle its samples.
        if self.mode() != Mode::Spi
            && let Some(at) = self.st.rx.as_ref().and_then(Sampler::end)
        {
            ctx.schedule(at, T_RX);
        }
    }

    /// Takes the samples up to now and delivers a complete character.
    pub(super) fn settle_samples(&mut self, ctx: &mut Ctx) {
        let Some(mut rx) = self.st.rx.take() else {
            return;
        };
        rx.advance(ctx.now(), self.st.line);
        if self.mode() == Mode::Spi || !rx.false_start() && !rx.complete() {
            self.st.rx = Some(rx);
            return;
        }
        ctx.cancel(T_RX);
        if rx.false_start() {
            return;
        }
        let character = self.character().decode(rx.bits());
        let end = rx.plan.base + u64::from(rx.plan.bits) * rx.plan.period;
        if self.mode() == Mode::Lin {
            return self.lin_character(character, (rx.time, end), ctx);
        }
        let errors = [(character.parity_error, PE), (character.framing_error, FE)];
        for (_, flag) in errors.into_iter().filter(|(error, _)| *error) {
            self.raise(flag, ctx);
        }
        self.deliver(character.data, self.data_bits().div_ceil(8), ctx);
    }

    pub(super) fn word_received(&mut self, ctx: &mut Ctx) {
        let Some(rx) = self.st.rx.take() else { return };
        let bits = rx.plan.bits;
        let data = line_order(rx.bits(), bits, self.framecon(MSB)) as u16;
        self.deliver(data, bits.div_ceil(8), ctx);
    }

    /// Puts one element into the receive FIFO.
    pub(super) fn deliver(&mut self, data: u16, bytes: u8, ctx: &mut Ctx) {
        let (con, before) = (self.st.r.rxfifocon, self.st.rx_fifo.len());
        if con & OPEN == 0 {
            return;
        }
        let bytes = usize::from(bytes);
        if before + bytes > DEPTH {
            return self.raise(RFO, ctx);
        }
        self.st
            .rx_fifo
            .extend(data.to_le_bytes().iter().take(bytes));
        if Self::move_mode(con).drain_after_put(before, before + bytes, Self::level(con)) {
            self.raise(RFL, ctx);
        }
        self.update_rts(ctx);
    }

    pub(super) fn update_rts(&mut self, ctx: &mut Ctx) {
        let ready = self.st.rx_fifo.len() <= Self::level(self.st.r.rxfifocon);
        let active_high = self.st.r.iocr & RCPOL == 0;
        self.st.pins.set(PORT_RTS, ready == active_high, ctx);
    }
}
