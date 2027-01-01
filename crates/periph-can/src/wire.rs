//! Bit-level CAN bus with transceivers.

use crate::state;
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_periph::StateError;

/// Purpose: Static transceiver model: propagation delays and standby.
/// Constraints: Delays are fixed values from the board definition. Slope, common-mode voltage
/// and the dominant time-out of real transceivers are not modeled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transceiver {
    /// TXD change to bus change, in picoseconds.
    pub tx_delay_ps: u64,
    /// Bus change to RXD change, in picoseconds.
    pub rx_delay_ps: u64,
    /// In standby the transmitter is off and RXD stays recessive.
    pub standby: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Change {
    Driver { node: usize, recessive: bool },
    Receiver { node: usize, recessive: bool },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Port {
    transceiver: Transceiver,
    /// Level at the TXD input.
    txd: bool,
    /// Level the node's driver puts on the bus. `true` is recessive.
    driver: bool,
    rxd: bool,
}

/// Purpose: Wired-AND CAN bus between transceivers: any dominant driver wins.
/// Requirements: None
/// Plans: 77@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: e200-rs crates/sim-peripherals/src/comms/can/wire.rs
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanWire {
    ports: Vec<Port>,
    /// Pending changes in time order. Equal times keep the order of insertion.
    queue: Vec<(SimTime, Change)>,
    bus: bool,
    /// Test disturbance: forces the bus level.
    forced: Option<bool>,
}

impl CanWire {
    pub fn new(transceivers: &[Transceiver]) -> Self {
        CanWire {
            ports: transceivers
                .iter()
                .map(|&transceiver| Port {
                    transceiver,
                    txd: true,
                    driver: true,
                    rxd: true,
                })
                .collect(),
            queue: Vec::new(),
            bus: true,
            forced: None,
        }
    }

    pub fn save(&self) -> Vec<u8> {
        state::save(self)
    }
    pub fn load(bytes: &[u8]) -> Result<Self, StateError> {
        state::load(bytes, |_| true)
    }

    /// Bus level. `true` is recessive.
    pub fn level(&self) -> bool {
        self.bus
    }

    /// The TXD pin of a node has this level. An undriven TXD is recessive. A level that did not
    /// change has no effect, so the caller may report all pins after each step.
    pub fn set_txd(&mut self, now: SimTime, node: usize, recessive: bool) {
        if let Some(p) = self.ports.get_mut(node)
            && p.txd != recessive
        {
            p.txd = recessive;
            self.drive(now, node);
        }
    }

    pub fn set_standby(&mut self, now: SimTime, node: usize, standby: bool) {
        if let Some(p) = self.ports.get_mut(node) {
            p.transceiver.standby = standby;
            let recessive = standby || self.bus;
            self.drive(now, node);
            self.push(now, 0, Change::Receiver { node, recessive });
        }
    }

    fn drive(&mut self, now: SimTime, node: usize) {
        if let Some(p) = self.ports.get(node) {
            let recessive = p.txd || p.transceiver.standby;
            let delay = p.transceiver.tx_delay_ps;
            self.push(now, delay, Change::Driver { node, recessive });
        }
    }

    /// Forces the bus dominant or recessive, or ends the disturbance.
    pub fn force(&mut self, now: SimTime, level: Option<bool>) {
        self.forced = level;
        self.resolve(now);
    }

    fn push(&mut self, now: SimTime, delay: u64, change: Change) {
        let at = now.after(delay).unwrap_or(SimTime::MAX);
        let i = self.queue.partition_point(|(t, _)| *t <= at);
        self.queue.insert(i, (at, change));
    }

    fn resolve(&mut self, now: SimTime) {
        let level = self
            .forced
            .unwrap_or_else(|| self.ports.iter().all(|p| p.driver));
        if level == self.bus {
            return;
        }
        self.bus = level;
        for node in 0..self.ports.len() {
            let t = self.ports[node].transceiver;
            let recessive = level || t.standby;
            self.push(now, t.rx_delay_ps, Change::Receiver { node, recessive });
        }
    }

    pub fn next_event(&self) -> Option<SimTime> {
        self.queue.first().map(|(t, _)| *t)
    }

    /// Handles everything due at or before `now`. Returns RXD changes as (node, recessive).
    pub fn advance(&mut self, now: SimTime) -> Vec<(usize, bool)> {
        let mut out = Vec::new();
        while self.queue.first().is_some_and(|(t, _)| *t <= now) {
            let (at, change) = self.queue.remove(0);
            match change {
                Change::Driver { node, recessive } => {
                    if let Some(p) = self.ports.get_mut(node) {
                        p.driver = recessive;
                    }
                    self.resolve(at);
                }
                Change::Receiver { node, recessive } => {
                    if let Some(p) = self.ports.get_mut(node)
                        && p.rxd != recessive
                    {
                        p.rxd = recessive;
                        out.push((node, recessive));
                    }
                }
            }
        }
        out
    }
}
