//! Driver `IfxI2c_I2c` with a memory on the wires.
//!
//! fI2C is 100 MHz and RMC 1. For 400 kbit/s the driver sets DEC 124 and INC 1: a period of 251
//! cycles = 2.51 us.
//!
//! Requirements: None
//! Plans: 36@plans/20270101_151936_i2c-eeprom.md

use crate::bench::Bench;
use periph_serial::I2c;
use periph_serial::wire::{I2cAnswer, I2cEndpoint, I2cEvent};
use sim_periph::{Clock, Requester};
use tricore_memory::{BusErrorKind, Width};

const CLC1: u32 = 0x00;
const RUNCTRL: u32 = 0x10;
const ENDDCTRL: u32 = 0x14;
const FDIVCFG: u32 = 0x18;
const ADDRCFG: u32 = 0x20;
const BUSSTAT: u32 = 0x24;
const FIFOCFG: u32 = 0x28;
const MRPSCTRL: u32 = 0x2C;
const TPSCTRL: u32 = 0x34;
const ERRIRQSM: u32 = 0x60;
const ERRIRQSS: u32 = 0x64;
const PIRQSM: u32 = 0x70;
const PIRQSS: u32 = 0x74;
const PIRQSC: u32 = 0x78;
const RIS: u32 = 0x80;
const IMSC: u32 = 0x84;
const ICR: u32 = 0x8C;
const TXD: u32 = 0x8000;
const RXD: u32 = 0xC000;
const CLC: u32 = 0x1_0000;
const GPCTL: u32 = 0x1_0008;

const MASTER: u32 = 1 << 19;
const FLOW: u32 = 3 << 16;
const BURST_REQUESTS: u32 = 0xC;
const AL: u32 = 1 << 3;
const NACK: u32 = 1 << 4;
const TX_END: u32 = 1 << 5;
const RX: u32 = 1 << 6;

const IDLE: u32 = 0;
const BUSY_MASTER: u32 = 2;

#[derive(Debug, PartialEq)]
enum Status {
    Ok,
    Nak,
    BusNotFree,
    ArbitrationLost,
    /// `IFXI2C_POLL_TIMEOUT`.
    Error,
}

/// A memory of 256 bytes at address 0x50.
#[derive(Default)]
struct Memory {
    bus: I2cEndpoint,
    bytes: Vec<u8>,
    pointer: u8,
    /// Bytes since the start condition.
    received: usize,
}

impl Memory {
    fn react(&mut self, event: Option<I2cEvent>) {
        match event {
            Some(I2cEvent::Start) => self.received = 0,
            Some(I2cEvent::Byte(byte)) => {
                let answer = match (self.received, byte) {
                    (0, 0xA0) => I2cAnswer::Receive,
                    (0, 0xA1) => I2cAnswer::Send,
                    (0, _) => I2cAnswer::Ignore,
                    (1, _) => {
                        self.pointer = byte;
                        I2cAnswer::Receive
                    }
                    _ => {
                        self.bytes[usize::from(self.pointer)] = byte;
                        self.pointer = self.pointer.wrapping_add(1);
                        I2cAnswer::Receive
                    }
                };
                self.received += 1;
                self.bus.answer(answer);
            }
            Some(I2cEvent::Wanted) => {
                self.bus.load(self.bytes[usize::from(self.pointer)]);
                self.pointer = self.pointer.wrapping_add(1);
            }
            _ => {}
        }
    }
}

struct Rig {
    b: Bench,
    i: usize,
    memory: Memory,
    /// Defects: a line that something else holds low.
    scl_low: bool,
    sda_low: bool,
}

impl Rig {
    /// `IfxI2c_I2c_initModule` for pins with input B.
    fn new(fifocfg: u32) -> Self {
        let mut b = Bench::default();
        let i = b.add(I2c::new(), &[(Clock::I2c, 100_000_000)]);
        b.w(i, CLC, 0);
        assert_eq!(b.r(i, CLC) & 2, 0);
        b.w(i, CLC1, 1 << 8 | 3);
        b.w(i, CLC1, 1 << 8);
        assert_eq!(b.r(i, CLC1), 1 << 8);
        b.w(i, RUNCTRL, 0);
        b.w(i, ADDRCFG, MASTER);
        b.w(i, FIFOCFG, FLOW | fifocfg);
        b.w(i, FDIVCFG, 1 << 16 | 124);
        b.w(i, GPCTL, 1);
        b.w(i, PIRQSM, 0x78);
        b.w(i, ERRIRQSM, 0xF);
        b.w(i, RUNCTRL, 1);
        let memory = Memory {
            bytes: (0..=255).map(|n: u8| n.wrapping_mul(7)).collect(),
            ..Memory::default()
        };
        Rig {
            b,
            i,
            memory,
            scl_low: false,
            sda_low: false,
        }
    }
    fn r(&mut self, offset: u32) -> u32 {
        self.b.r(self.i, offset)
    }
    fn w(&mut self, offset: u32, value: u32) {
        self.b.w(self.i, offset, value);
    }
    /// 50 ns on the wires. The master changes one line at a time, far more slowly.
    fn pass(&mut self) {
        self.b.run_for(50);
        let out = |b: &Bench, name| b.level(0, name).unwrap_or(true);
        let scl = out(&self.b, "SCL") && !self.scl_low;
        let sda = out(&self.b, "SDA") && !self.sda_low;
        let event = self.memory.bus.clock(scl);
        self.memory.react(event);
        let event = self.memory.bus.data(sda && !self.memory.bus.low());
        self.memory.react(event);
        self.b.set(self.i, "SCLB", scl);
        let sda = sda && !self.memory.bus.low();
        self.b.set(self.i, "SDAB", sda);
    }
    /// `false` after 10 ms.
    fn poll(&mut self, offset: u32, mask: u32) -> bool {
        for _ in 0..200_000 {
            if self.r(offset) & mask != 0 {
                return true;
            }
            self.pass();
        }
        false
    }
    fn bus_status(&mut self) -> u32 {
        self.r(BUSSTAT) & 3
    }
    fn free(&mut self) -> bool {
        [IDLE, BUSY_MASTER].contains(&self.bus_status())
    }
    /// What both functions do with the flags after the data.
    fn end(&mut self) -> Status {
        if !self.poll(RIS, !0) {
            return Status::Error;
        }
        let flags = self.r(PIRQSS);
        if flags & AL != 0 {
            self.w(PIRQSC, AL);
            return Status::ArbitrationLost;
        }
        self.w(PIRQSC, flags & NACK);
        if !self.poll(PIRQSS, TX_END) {
            return Status::Error;
        }
        self.w(PIRQSC, TX_END);
        if flags & NACK != 0 {
            Status::Nak
        } else {
            Status::Ok
        }
    }
    fn burst(&mut self, lsb: u32) -> usize {
        let words = 1 << (self.r(FIFOCFG) >> lsb & 3);
        if self.r(RIS) & BURST_REQUESTS != 0 {
            words
        } else {
            1
        }
    }

    /// `IfxI2c_I2c_write2`.
    fn write(&mut self, address: u32, data: &[u8]) -> Status {
        if !self.free() {
            return Status::BusNotFree;
        }
        let step = 1 << (self.r(FIFOCFG) >> 12 & 3);
        let all: Vec<u8> = [address as u8].iter().chain(data).copied().collect();
        self.w(TPSCTRL, all.len() as u32);
        let mut bytes = all.into_iter();
        while bytes.len() > 0 {
            if !self.poll(RIS, !0) {
                return Status::Error;
            }
            if self.r(RIS) & 0xF == 0 {
                break;
            }
            for _ in 0..self.burst(4) {
                let mut word = 0;
                for lane in (0..4).step_by(step) {
                    word |= u32::from(bytes.next().unwrap_or(0xEE)) << (8 * lane);
                }
                self.w(TXD, word);
            }
            self.w(ICR, 0xF);
        }
        self.end()
    }
    /// `IfxI2c_I2c_read2`.
    fn read(&mut self, address: u32, size: usize) -> Result<Vec<u8>, Status> {
        if !self.free() {
            return Err(Status::BusNotFree);
        }
        let step = 1 << (self.r(FIFOCFG) >> 8 & 3);
        self.w(TPSCTRL, 1);
        self.w(MRPSCTRL, size as u32);
        assert!(self.poll(RIS, 0xF));
        self.w(TXD, address | 1);
        self.w(ICR, 0xF);
        assert!(self.poll(RIS, !0));
        if self.r(PIRQSS) & RX == 0 {
            return Err(self.end());
        }
        self.w(PIRQSC, RX);
        let mut data = vec![];
        while data.len() < size {
            assert!(self.poll(RIS, !0));
            assert_ne!(self.r(RIS) & 0xF, 0, "after {} bytes", data.len());
            for _ in 0..self.burst(0) {
                let word = self.r(RXD).to_le_bytes();
                data.extend(word.iter().step_by(step));
            }
            self.w(ICR, 0xF);
        }
        data.truncate(size);
        match self.end() {
            Status::Ok => Ok(data),
            other => Err(other),
        }
    }
    /// `IfxI2c_releaseBus`.
    fn release(&mut self) {
        if self.bus_status() != IDLE {
            self.w(ENDDCTRL, 2);
            assert!(self.poll(PIRQSS, TX_END));
            self.w(PIRQSC, TX_END);
        }
        assert_eq!(self.bus_status(), IDLE);
    }
}

#[test]
fn a_memory_is_written_and_read() {
    let mut r = Rig::new(0);
    assert_eq!(r.write(0xA0, &[0x10, 1, 2, 3, 4, 5]), Status::Ok);
    assert_eq!(r.bus_status(), BUSY_MASTER);
    r.release();
    assert_eq!(r.memory.bytes[0x0F..0x15], [105, 1, 2, 3, 4, 5]);
    // The start condition is repeated between the address and the data.
    assert_eq!(r.write(0xA0, &[0x0F]), Status::Ok);
    assert_eq!(r.read(0xA0, 7), Ok(vec![105, 1, 2, 3, 4, 5, 147]));
    r.release();
    assert_eq!((r.r(ERRIRQSS), r.r(PIRQSS)), (0, 0));
    assert!(r.b.unsupported.is_empty());
}

#[test]
fn the_clock_has_the_rate_of_the_driver() {
    let mut r = Rig::new(0);
    let from = r.b.now;
    assert_eq!(r.write(0xA0, &[0]), Status::Ok);
    let clock = r.b.edges(r.i, "SCL", from);
    let falls: Vec<u64> = clock.iter().filter(|e| !e.1).map(|e| e.0).collect();
    // The edge of the start condition, and of 18 bits. The inputs follow within 50 ns here.
    assert_eq!(falls.len(), 19);
    for pair in falls[1..9].windows(2) {
        let period = pair[1] - pair[0];
        assert!((2510..=2560).contains(&period), "{period} ns");
    }
}

#[test]
fn packets_longer_than_the_fifo_in_every_shape() {
    for (burst, align) in (0..3).flat_map(|b| (0..3).map(move |a| (b, a))) {
        let shape = burst | burst << 4 | align << 8 | align << 12;
        let mut r = Rig::new(shape);
        for size in [1, 4, 5, 37, 100] {
            let data: Vec<u8> = (0..size).map(|n| n as u8 ^ 0x5A).collect();
            let all: Vec<u8> = [0x20].iter().chain(&data).copied().collect();
            assert_eq!(r.write(0xA0, &all), Status::Ok, "{shape:#x}");
            assert_eq!(r.write(0xA0, &[0x20]), Status::Ok);
            assert_eq!(r.read(0xA0, size), Ok(data), "{shape:#x}");
            r.release();
        }
        assert_eq!(r.r(ERRIRQSS), 0);
    }
}

#[test]
fn a_missing_acknowledge_ends_the_packet() {
    let mut r = Rig::new(0);
    assert_eq!(r.write(0xA2, &[7; 60]), Status::Nak);
    r.release();
    assert_eq!(r.read(0xA2, 4), Err(Status::Nak));
    // The driver may go on without a stop condition.
    assert_eq!(r.write(0xA0, &[0, 9]), Status::Ok);
    r.release();
    assert_eq!((r.memory.bytes[0], r.r(ERRIRQSS)), (9, 0));

    // With SONA and SOPE the module makes the stop condition itself.
    r.w(ADDRCFG, MASTER | 3 << 20);
    assert_eq!(r.write(0xA2, &[7]), Status::Nak);
    assert_eq!(r.bus_status(), IDLE);
    assert_eq!(r.write(0xA0, &[7]), Status::Ok);
    assert_eq!(r.bus_status(), IDLE);
}

#[test]
fn a_held_line_is_noticed() {
    let mut r = Rig::new(0);
    r.sda_low = true;
    r.pass();
    assert_eq!(r.write(0xA0, &[0]), Status::BusNotFree);
    r.sda_low = false;
    r.pass();
    assert_eq!(r.write(0xA0, &[0]), Status::Ok);
    r.sda_low = true;
    assert_eq!(r.write(0xA0, &[0]), Status::ArbitrationLost);
    r.sda_low = false;
    r.pass();
    assert_eq!(r.write(0xA0, &[0]), Status::Ok);
    r.release();
    // Nothing happens while the clock is held, and the driver gives up.
    r.w(TPSCTRL, 1);
    r.w(TXD, 0xA0);
    r.w(ICR, 0xF);
    while r.b.level(r.i, "SCL") != Some(false) {
        r.pass();
    }
    r.scl_low = true;
    assert!(!r.poll(RIS, !0));
    // A device may do that for a while.
    r.scl_low = false;
    assert_eq!(r.end(), Status::Ok);
}

#[test]
fn requests_reach_the_router() {
    let mut r = Rig::new(0);
    r.w(IMSC, 0x3F);
    let from = r.b.now;
    assert_eq!(r.write(0xA2, &[0]), Status::Nak);
    assert_eq!(r.b.services(r.i, "DTR", from).len(), 1);
    // NACK and TX_END.
    assert_eq!(r.b.services(r.i, "P", from).len(), 2);
    r.w(TXD, 0);
    assert_eq!(r.b.services(r.i, "ERR", from).len(), 0);
    r.w(ICR, 0);
    r.release();
    assert_eq!(r.write(0xA0, &[0]), Status::Ok);
    r.w(TXD, 0);
    assert_eq!(r.b.services(r.i, "ERR", from).len(), 1);
    assert_eq!((r.r(ERRIRQSS), r.r(RIS)), (8, 0x10));
}

#[test]
fn what_has_no_model_stops_with_a_name() {
    let mut r = Rig::new(0);
    for (offset, value) in [
        (ADDRCFG, 0),
        (ENDDCTRL, 1),
        (FIFOCFG, FLOW | 1 << 18),
        (0x90, 1),
    ] {
        let error = r.b.try_write(r.i, offset, value).expect_err("no model");
        assert!(matches!(error.kind, BusErrorKind::Unsupported { .. }));
    }
    // The master code of the high speed mode.
    r.w(TPSCTRL, 1);
    r.w(TXD, 0x0E);
    (0..200).for_each(|_| r.pass());
    assert_eq!(r.b.unsupported, ["I2C high speed mode"]);
}

#[test]
fn protection_and_reset() {
    let mut r = Rig::new(0);
    let closed = Requester {
        endinit_open: false,
        ..Requester::OPEN
    };
    for offset in [CLC, CLC1, 0x1_0014] {
        let result =
            r.b.call_as(r.i, closed, |p, ctx| p.write(offset, Width::Word, 1, ctx));
        assert_eq!(result.expect_err("closed").kind, BusErrorKind::Denied);
    }
    r.w(0x1_0014, 1);
    r.w(0x1_0018, 1);
    assert_eq!((r.r(0x1_0014), r.r(RUNCTRL), r.r(ADDRCFG)), (2, 0, 0));
    r.w(0x1_001C, 1);
    assert_eq!(r.r(0x1_0014), 0);
}
