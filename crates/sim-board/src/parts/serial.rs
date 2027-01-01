//! The other end of a serial line, such as the virtual COM port of the debugger.

use super::Part;
use periph_serial::wire::{UartDecoder, UartEncoder};
use periph_serial::{Character, CharacterFormat};
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use sim_nets::Drive;

/// A character from the chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Received {
    /// The middle of its last stop bit.
    pub time: SimTime,
    pub character: Character,
}

/// A terminal: it shows what the chip sends, and sends what the user types.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Terminal {
    decoder: UartDecoder,
    encoder: UartEncoder,
    line: bool,
    received: Vec<Received>,
}

impl Terminal {
    /// The `TX` pad of the chip.
    pub(crate) const FROM_CHIP: usize = 0;
    /// The `RX` pad of the chip.
    pub(crate) const TO_CHIP: usize = 1;

    pub(crate) fn new(baud: Rate) -> Self {
        let format = CharacterFormat::EIGHT_N_ONE;
        Terminal {
            decoder: UartDecoder::new(baud, format),
            encoder: UartEncoder::new(baud, format),
            line: true,
            received: Vec::new(),
        }
    }
    pub fn send(&mut self, now: SimTime, bytes: &[u8]) {
        for byte in bytes {
            self.encoder.send(now, u16::from(*byte));
        }
    }
    pub fn received(&self) -> &[Received] {
        &self.received
    }
    /// The bytes of all characters, damaged ones included.
    pub fn bytes(&self) -> Vec<u8> {
        let all = self.received.iter();
        all.map(|r| r.character.data as u8).collect()
    }
    fn keep(&mut self, time: SimTime, character: Option<Character>) {
        self.received
            .extend(character.map(|character| Received { time, character }));
    }
}

impl Part for Terminal {
    fn input(&mut self, now: SimTime, pin: usize, level: Option<bool>) {
        if pin == Self::FROM_CHIP {
            let end = self.decoder.deadline().unwrap_or(now).min(now);
            // The receiver has a pull-up, so an open line is idle.
            let done = self.decoder.edge(now, level.unwrap_or(true));
            self.keep(end, done);
        }
    }
    fn output(&self, pin: usize) -> Drive {
        if pin == Self::TO_CHIP {
            Drive::strong(self.line)
        } else {
            Drive::Released
        }
    }
    fn next_event(&self) -> Option<SimTime> {
        let ends = [self.encoder.deadline(), self.decoder.deadline()];
        ends.into_iter().flatten().min()
    }
    fn advance(&mut self, now: SimTime) {
        if let Some(end) = self.decoder.deadline().filter(|at| *at <= now) {
            let done = self.decoder.poll(now);
            self.keep(end, done);
        }
        if self.encoder.deadline().is_some_and(|at| at <= now) {
            self.line = self.encoder.step(now);
        }
    }
}
