//! The slave: an endpoint that the select and clock inputs drive.

use super::*;
use crate::wire::{SpiEndpoint, SpiFormat};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Slave {
    /// Exists while the slave is selected.
    endpoint: Option<SpiEndpoint>,
    /// The word from the FIFO for the next transfer. It survives until its first clock edge.
    staged: Option<u32>,
}

impl Slave {
    pub(super) fn selected(&self) -> bool {
        self.endpoint.is_some()
    }
}

impl Qspi {
    /// Stages the next word while selected.
    pub(super) fn feed_slave(&mut self, ctx: &mut Ctx) {
        self.load_configuration(ctx);
        if !self.globalcon(EN) || !self.st.slave.selected() || self.st.slave.staged.is_some() {
            return;
        }
        let between_words = self
            .st
            .slave
            .endpoint
            .as_ref()
            .is_some_and(|e| e.partial() == 0);
        if !between_words {
            return;
        }
        let Some(word) = self.take_data(ctx) else {
            return;
        };
        self.st.slave.staged = Some(word);
        if let Some(endpoint) = &mut self.st.slave.endpoint {
            endpoint.load(word);
        }
        self.drive_slave_output(ctx);
    }

    /// An input, or what selects one, changed.
    pub(super) fn follow(&mut self, ctx: &mut Ctx) {
        if !self.is_slave() {
            return;
        }
        let pisel = self.st.r.pisel;
        let Some(select) = field(pisel, 12, 3).checked_sub(1) else {
            if self.globalcon(EN) {
                ctx.unsupported("QSPI slave without a select input");
            }
            return;
        };
        let active = self.globalcon(EN) && !self.input_level(PORT_SLSIA, select);
        if active != self.st.slave.selected() {
            if active {
                self.begin_slave(ctx);
            } else {
                self.end_slave(ctx);
            }
        }
        let clock = self.input_level(PORT_SCLKA, field(pisel, 8, 3));
        let data = self.input_level(PORT_MTSRA, field(pisel, 4, 3));
        self.shift_slave(clock, data, ctx);
        self.drive_slave_output(ctx);
    }

    fn begin_slave(&mut self, ctx: &mut Ctx) {
        self.load_configuration(ctx);
        let (bacon, econ) = (self.bacon(), self.econ(0));
        let bits = bacon.bits(self.st.r.xxlcon);
        if bits > 32 || econ.parity() {
            return ctx.unsupported("QSPI slave with parity or more than 32 bits");
        }
        let mut endpoint = SpiEndpoint::new(SpiFormat {
            clock_idle_high: econ.idle_high(),
            latch_on_trailing: econ.shift_on_leading(),
            bits: bits as u8,
            msb_first: bacon.msb_first(),
        });
        endpoint.select(true);
        if let Some(word) = self.st.slave.staged {
            endpoint.load(word);
        }
        self.st.slave.endpoint = Some(endpoint);
        self.transition(Transition::StartOfFrame, ctx);
        self.feed_slave(ctx);
    }
    fn end_slave(&mut self, ctx: &mut Ctx) {
        let Some(endpoint) = self.st.slave.endpoint.take() else {
            return;
        };
        if endpoint.partial() > 0 {
            self.raise(E_SLSI, ctx);
        }
        self.transition(Transition::EndOfFrame, ctx);
    }

    fn shift_slave(&mut self, clock: bool, data: bool, ctx: &mut Ctx) {
        let idle = self.econ(0).idle_high();
        let Some(endpoint) = &mut self.st.slave.endpoint else {
            return;
        };
        let begins = endpoint.partial() == 0 && endpoint.level() == idle && clock != idle;
        let received = {
            // Data that changes with a latching edge arrives too late for it.
            let received = endpoint.clock(clock);
            endpoint.data(data);
            received
        };
        if begins && self.st.slave.staged.take().is_none() {
            self.raise(E_TX_UNDERFLOW, ctx);
        }
        if let Some(word) = received {
            self.deliver(word, ctx);
            self.feed_slave(ctx);
        }
    }
    pub(super) fn drive_slave_output(&mut self, ctx: &mut Ctx) {
        let output = self
            .st
            .slave
            .endpoint
            .as_ref()
            .and_then(SpiEndpoint::output);
        let idle = self.globalcon(STIP);
        self.st.pins.set(PORT_MRST, output.unwrap_or(idle), ctx);
    }
}
