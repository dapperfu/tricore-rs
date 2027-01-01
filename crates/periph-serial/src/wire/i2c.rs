//! The bus interface of an I2C device that a master addresses.

use serde::{Deserialize, Serialize};

/// What the device has to react to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum I2cEvent {
    /// A start condition, also a repeated one. The next byte is an address.
    Start,
    /// A complete byte. Without an [`answer`](I2cEndpoint::answer) the device does not
    /// acknowledge it.
    Byte(u8),
    /// The master reads: [`load`](I2cEndpoint::load) the next byte now.
    Wanted,
    Stop,
}

/// How the device goes on after a byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum I2cAnswer {
    /// No acknowledge. The device ignores the bus until the next start condition.
    Ignore,
    /// Acknowledge, and receive another byte.
    Receive,
    /// Acknowledge, and send.
    Send,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Idle,
    /// Bits received so far.
    Receive(u8),
    Acknowledge(I2cAnswer),
    /// Bits that the master has taken, and the byte.
    Send(u8, u8),
    /// The master acknowledges. `Some(true)` if it wants more.
    Listen(Option<bool>),
}

/// An I2C device endpoint, without time: it reacts to levels.
///
/// Purpose: Know the bus protocol in one place, for every device that a board has.
/// Constraints: It never holds the clock low.
/// Requirements: None
/// Plans: 36@plans/20270101_151936_i2c-eeprom.md
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct I2cEndpoint {
    clock: bool,
    data: bool,
    phase: Phase,
    shift: u8,
    answer: I2cAnswer,
    low: bool,
}

impl Default for I2cEndpoint {
    fn default() -> Self {
        I2cEndpoint {
            clock: true,
            data: true,
            phase: Phase::Idle,
            shift: 0,
            answer: I2cAnswer::Ignore,
            low: false,
        }
    }
}

impl I2cEndpoint {
    /// Whether the device pulls the data line low.
    pub fn low(&self) -> bool {
        self.low
    }
    /// The answer to the last [`I2cEvent::Byte`].
    pub fn answer(&mut self, answer: I2cAnswer) {
        self.answer = answer;
    }
    /// The answer to [`I2cEvent::Wanted`].
    pub fn load(&mut self, byte: u8) {
        self.phase = Phase::Send(0, byte);
        self.low = byte & 0x80 == 0;
    }

    /// The level of the data line.
    pub fn data(&mut self, level: bool) -> Option<I2cEvent> {
        if level == self.data {
            return None;
        }
        self.data = level;
        if !self.clock {
            return None;
        }
        self.low = false;
        if level {
            self.phase = Phase::Idle;
            return Some(I2cEvent::Stop);
        }
        self.phase = Phase::Receive(0);
        Some(I2cEvent::Start)
    }

    /// The level of the clock line.
    pub fn clock(&mut self, level: bool) -> Option<I2cEvent> {
        if level == self.clock {
            return None;
        }
        self.clock = level;
        if level { self.rise() } else { self.fall() }
    }

    fn rise(&mut self) -> Option<I2cEvent> {
        match self.phase {
            Phase::Receive(bits) if bits < 8 => {
                self.shift = self.shift << 1 | u8::from(self.data);
                self.phase = Phase::Receive(bits + 1);
                if bits == 7 {
                    self.answer = I2cAnswer::Ignore;
                    return Some(I2cEvent::Byte(self.shift));
                }
            }
            Phase::Listen(_) => self.phase = Phase::Listen(Some(!self.data)),
            _ => {}
        }
        None
    }

    fn fall(&mut self) -> Option<I2cEvent> {
        match self.phase {
            Phase::Receive(8) if self.answer == I2cAnswer::Ignore => self.phase = Phase::Idle,
            Phase::Receive(8) => {
                self.phase = Phase::Acknowledge(self.answer);
                self.low = true;
            }
            Phase::Acknowledge(answer) => {
                self.low = false;
                self.phase = Phase::Receive(0);
                if answer == I2cAnswer::Send {
                    return Some(I2cEvent::Wanted);
                }
            }
            Phase::Send(7, _) => {
                self.low = false;
                self.phase = Phase::Listen(None);
            }
            Phase::Send(bits, byte) => {
                self.phase = Phase::Send(bits + 1, byte);
                self.low = byte << (bits + 1) & 0x80 == 0;
            }
            Phase::Listen(Some(true)) => return Some(I2cEvent::Wanted),
            Phase::Listen(_) => self.phase = Phase::Idle,
            _ => {}
        }
        None
    }
}
