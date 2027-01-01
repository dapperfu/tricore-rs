//! Edges at the clock outputs EXTCLK0 and EXTCLK1.
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, TickClock};
use sim_nets::Drive;
use sim_periph::{Ctx, Port, Token};

/// Purpose: Turn the rate of a clock output into edges at its pad.
/// Rationale: Each edge is an event, so an output costs time only while EXTCON enables it.
/// Assumptions: The duty cycle is 50 %, and a new rate starts with a rising edge. A disabled
/// output is low.
/// Requirements: None
/// Plans: None
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct ClockOutput {
    port: u16,
    token: u32,
    rate: Option<Rate>,
    /// Counts the half periods since the last change of the rate.
    halves: Option<TickClock>,
    edges: u64,
}

impl ClockOutput {
    pub fn new(port: Port, token: u32) -> Self {
        ClockOutput {
            port: port.0,
            token,
            rate: None,
            halves: None,
            edges: 0,
        }
    }
    pub fn token(&self) -> Token {
        Token(self.token)
    }

    /// Stops the output at a low level.
    pub fn reset(&mut self, ctx: &mut Ctx) {
        ctx.cancel(self.token());
        *self = Self::new(Port(self.port), self.token);
        self.drive(false, ctx);
    }

    pub fn set_rate(&mut self, rate: Option<Rate>, ctx: &mut Ctx) {
        if rate == self.rate {
            return;
        }
        self.reset(ctx);
        self.rate = rate;
        self.halves = rate
            .and_then(|r| r.multiplied_by(2))
            .map(|r| TickClock::new(ctx.now(), r));
        if self.halves.is_some() {
            self.edge(ctx);
        }
    }

    /// Makes the edge that is due now and schedules the next one.
    pub fn edge(&mut self, ctx: &mut Ctx) {
        let Some(halves) = &self.halves else {
            return;
        };
        self.drive(self.edges.is_multiple_of(2), ctx);
        self.edges += 1;
        if let Ok(at) = halves.edge(self.edges) {
            ctx.schedule(at, self.token());
        }
    }

    fn drive(&self, high: bool, ctx: &mut Ctx) {
        ctx.output(Port(self.port), Drive::strong(high));
    }
}
