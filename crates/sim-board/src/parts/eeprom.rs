//! A serial EEPROM of the type 24AA02E48, with the EUI-48 address that its maker put in.

use super::Part;
use periph_serial::wire::{I2cAnswer, I2cEndpoint, I2cEvent};
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_nets::Drive;

/// The longest time of a write cycle, 5 ms. The typical one is 3 ms.
const WRITE_CYCLE: u64 = 5_000_000_000;
/// The first address of the write protected half.
const PROTECTED: u8 = 0x80;
/// The offset within a page. A page has 8 bytes.
const OFFSET: u8 = 7;
/// The upper four bits of its bus address. It ignores the other three.
const CONTROL_CODE: u8 = 0b1010;
/// The example of the data sheet. Every real part has its own.
const EUI_48: [u8; 6] = [0x00, 0x04, 0xA3, 0x12, 0x34, 0x56];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Expected {
    Control,
    Address,
    Data,
}

/// Purpose: Let firmware keep data over a reset, and read the address of the board.
/// Assumptions: A write to the protected half is acknowledged and starts no write cycle. The data
/// sheet says only that it is inhibited.
/// Constraints: The content lives as long as the board. A new part is erased except for its
/// address.
/// Requirements: None
/// Plans: 37@plans/20270101_151936_i2c-eeprom.md
/// Reference: Microchip 24AA02E48 data sheet, chapters 5 to 9
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Eeprom {
    bus: I2cEndpoint,
    memory: Vec<u8>,
    pointer: u8,
    expected: Expected,
    /// Data that the next stop condition writes.
    page: Vec<(u8, u8)>,
    busy_until: SimTime,
}

impl Eeprom {
    pub(crate) const CLOCK: usize = 0;
    pub(crate) const DATA: usize = 1;
    /// The name of the part in the definitions of the boards.
    pub(crate) const PART: &str = "24AA02E48";

    pub(crate) fn new() -> Self {
        let mut memory = vec![0xFF; 256 - EUI_48.len()];
        memory.extend(EUI_48);
        Eeprom {
            bus: I2cEndpoint::default(),
            memory,
            pointer: 0,
            expected: Expected::Control,
            page: Vec::new(),
            busy_until: SimTime::ZERO,
        }
    }
    /// All 256 bytes.
    pub fn memory(&self) -> &[u8] {
        &self.memory
    }

    fn receive(&mut self, now: SimTime, byte: u8) -> I2cAnswer {
        match self.expected {
            Expected::Control if byte >> 4 != CONTROL_CODE || now < self.busy_until => {
                I2cAnswer::Ignore
            }
            Expected::Control if byte & 1 != 0 => I2cAnswer::Send,
            Expected::Control => {
                self.expected = Expected::Address;
                I2cAnswer::Receive
            }
            Expected::Address => {
                self.pointer = byte;
                self.expected = Expected::Data;
                I2cAnswer::Receive
            }
            Expected::Data => {
                self.page.push((self.pointer, byte));
                let next = self.pointer.wrapping_add(1) & OFFSET;
                self.pointer = self.pointer & !OFFSET | next;
                I2cAnswer::Receive
            }
        }
    }
    fn write_page(&mut self, now: SimTime) {
        for (address, byte) in std::mem::take(&mut self.page) {
            if address < PROTECTED
                && let Some(cell) = self.memory.get_mut(usize::from(address))
            {
                *cell = byte;
                self.busy_until = SimTime(now.0.saturating_add(WRITE_CYCLE));
            }
        }
    }
    fn react(&mut self, now: SimTime, event: I2cEvent) {
        match event {
            I2cEvent::Start => {
                self.expected = Expected::Control;
                self.page.clear();
            }
            I2cEvent::Byte(byte) => {
                let answer = self.receive(now, byte);
                self.bus.answer(answer);
            }
            I2cEvent::Wanted => {
                let byte = self.memory.get(usize::from(self.pointer));
                self.bus.load(byte.copied().unwrap_or(0xFF));
                self.pointer = self.pointer.wrapping_add(1);
            }
            I2cEvent::Stop => self.write_page(now),
        }
    }
}

impl Part for Eeprom {
    fn input(&mut self, now: SimTime, pin: usize, level: Option<bool>) {
        // A line without a valid level counts as released.
        let level = level.unwrap_or(true);
        let event = match pin {
            Self::CLOCK => self.bus.clock(level),
            Self::DATA => self.bus.data(level),
            _ => None,
        };
        if let Some(event) = event {
            self.react(now, event);
        }
    }
    fn output(&self, pin: usize) -> Drive {
        if pin == Self::DATA && self.bus.low() {
            Drive::strong(false)
        } else {
            Drive::Released
        }
    }
    fn next_event(&self) -> Option<SimTime> {
        None
    }
    fn advance(&mut self, _now: SimTime) {}
}
