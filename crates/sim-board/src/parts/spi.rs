//! An SPI device that answers with prepared words and keeps what it receives.

use super::Part;
use periph_serial::wire::{SpiEndpoint, SpiFormat};
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_nets::Drive;
use std::collections::VecDeque;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SpiDevice {
    endpoint: SpiEndpoint,
    idle_clock: bool,
    answers: VecDeque<u32>,
    received: Vec<(SimTime, u32)>,
}

impl SpiDevice {
    /// Active low.
    pub(crate) const SELECT: usize = 0;
    pub(crate) const CLOCK: usize = 1;
    pub(crate) const INPUT: usize = 2;
    pub(crate) const OUTPUT: usize = 3;

    pub(crate) fn new(format: SpiFormat) -> Self {
        SpiDevice {
            endpoint: SpiEndpoint::new(format),
            idle_clock: format.clock_idle_high,
            answers: VecDeque::new(),
            received: Vec::new(),
        }
    }
    /// Words to send, one per received word. The device sends 0 when there is none.
    pub fn answer(&mut self, words: &[u32]) {
        self.answers.extend(words);
        self.reload();
    }
    pub fn received(&self) -> &[(SimTime, u32)] {
        &self.received
    }
    fn reload(&mut self) {
        if !self.endpoint.loaded()
            && let Some(word) = self.answers.pop_front()
        {
            self.endpoint.load(word);
        }
    }
}

impl Part for SpiDevice {
    fn input(&mut self, now: SimTime, pin: usize, level: Option<bool>) {
        match pin {
            Self::SELECT => self.endpoint.select(level == Some(false)),
            Self::CLOCK => {
                let word = self.endpoint.clock(level.unwrap_or(self.idle_clock));
                if let Some(word) = word {
                    self.received.push((now, word));
                }
            }
            Self::INPUT => self.endpoint.data(level.unwrap_or(false)),
            _ => {}
        }
        self.reload();
    }
    fn output(&self, pin: usize) -> Drive {
        match self.endpoint.output() {
            Some(level) if pin == Self::OUTPUT => Drive::strong(level),
            _ => Drive::Released,
        }
    }
    fn next_event(&self) -> Option<SimTime> {
        None
    }
    fn advance(&mut self, _now: SimTime) {}
}
