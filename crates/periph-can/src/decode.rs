//! Decoder for the stuffed part of a frame, from SOF to the end of the CRC field.

use crate::confine::CanError;
use crate::crc::{crc_fd, crc15};
use crate::frame::{CanFormat, CanFrame, crc_width, data_len, stuff_count};
use serde::{Deserialize, Serialize};

/// Which CAN FD format a node understands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FdFormat {
    /// ISO 11898-1 format, not the original Bosch format.
    pub iso: bool,
    /// A recessive `res` bit is a protocol exception, not a form error.
    pub exception: bool,
}

/// What a bit meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    More,
    /// A recessive BRS bit: the data bit rate starts at its sample point.
    RateSwitch,
    /// A recessive `res` bit: a frame of a future format.
    Exception,
    /// The CRC field ended. The CRC delimiter is next.
    Done {
        crc_ok: bool,
    },
}

/// Purpose: Turn sampled bus bits back into a frame, for the protocol engine and for host tools
/// that analyze a recorded waveform.
/// Constraints: Feed one value per bit time, SOF first. A new frame needs a new decoder.
/// Requirements: None
/// Plans: 77@plans/20270101_013114_tricore-emulator-parallel-build.md
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decoder {
    fd: Option<FdFormat>,
    /// Bits without stuff bits.
    bits: Vec<bool>,
    /// Bits with dynamic stuff bits, for the CRC of CAN FD.
    raw: Vec<bool>,
    /// CRC field of CAN FD without fixed stuff bits, and its length on the wire.
    sequence: Vec<bool>,
    fixed: u32,
    run: u8,
    level: bool,
}

/// Position of the IDE bit in `bits`.
const IDE: usize = 13;

impl Decoder {
    /// `fd` is `None` for a node that accepts classic frames only.
    pub fn new(fd: Option<FdFormat>) -> Self {
        Decoder {
            fd,
            ..Default::default()
        }
    }

    /// Bits without stuff bits seen so far. This is also the position of the next bit.
    pub fn position(&self) -> usize {
        self.bits.len()
    }

    /// Whether the next bit is a dynamic stuff bit.
    pub fn expects_stuff_bit(&self) -> bool {
        self.run == 5 && !self.in_fd_crc()
    }

    /// Whether the next bit is the `res` bit of a CAN FD frame.
    pub fn expects_res(&self) -> bool {
        self.is_fd() && self.bits.len() == self.fdf_position() + 1
    }

    fn extended(&self) -> bool {
        self.bits.get(IDE) == Some(&true)
    }
    fn fdf_position(&self) -> usize {
        if self.extended() { 33 } else { 14 }
    }
    fn is_fd(&self) -> bool {
        self.bits.get(self.fdf_position()) == Some(&true)
    }
    /// Length of the part before the data field.
    fn header(&self) -> usize {
        match (self.extended(), self.is_fd()) {
            (false, false) => 19,
            (false, true) => 22,
            (true, false) => 39,
            (true, true) => 41,
        }
    }
    fn field(&self, from: usize, to: usize) -> u32 {
        self.bits.get(from..to).map_or(0, number)
    }

    fn format(&self) -> CanFormat {
        let fdf = self.fdf_position();
        match self.fd {
            Some(fd) if self.is_fd() => CanFormat::Fd {
                iso: fd.iso,
                brs: self.flag(fdf + 2),
                esi: self.flag(fdf + 3),
            },
            _ => CanFormat::Classic,
        }
    }
    fn flag(&self, at: usize) -> bool {
        self.bits.get(at) == Some(&true)
    }
    /// The RTR bit of a classic frame.
    fn remote(&self, format: CanFormat) -> bool {
        let rtr = if self.extended() { 32 } else { 12 };
        self.flag(rtr) && format == CanFormat::Classic
    }
    /// Purpose: Give the data length for each bit without the data.
    /// Requirements: None
    /// Plans: 33@plans/20270101_155719_faster-can.md
    fn data_len(&self) -> usize {
        let header = self.header();
        let format = self.format();
        data_len(
            format,
            self.remote(format),
            self.field(header - 4, header) as u8,
        )
    }

    /// The frame as far as it is known. Complete after [`Step::Done`].
    pub fn frame(&self) -> CanFrame {
        let header = self.header();
        let id = if self.extended() {
            self.field(1, 12) << 18 | self.field(14, 32)
        } else {
            self.field(1, 12)
        };
        let format = self.format();
        let mut frame = CanFrame {
            id,
            extended: self.extended(),
            remote: self.remote(format),
            format,
            dlc: self.field(header - 4, header) as u8,
            ..Default::default()
        };
        let len = frame.data_len();
        for (i, byte) in frame.data.iter_mut().take(len).enumerate() {
            *byte = self.field(header + 8 * i, header + 8 * i + 8) as u8;
        }
        frame
    }

    /// Length from SOF to the end of the data field, once the header is known.
    fn body_len(&self) -> Option<usize> {
        let header = self.header();
        if self.bits.len() < header {
            return None;
        }
        Some(header + 8 * self.data_len())
    }

    fn in_fd_crc(&self) -> bool {
        self.is_fd() && self.body_len() == Some(self.bits.len())
    }

    pub fn push(&mut self, bit: bool) -> Result<Step, CanError> {
        if self.in_fd_crc() {
            return self.push_fd_crc(bit);
        }
        let stuffed = self.run == 5;
        let equal = !self.raw.is_empty() && bit == self.level;
        if stuffed && equal {
            return Err(CanError::Stuff);
        }
        self.raw.push(bit);
        self.run = if equal { self.run + 1 } else { 1 };
        self.level = bit;
        let mut step = Step::More;
        if !stuffed {
            self.bits.push(bit);
            step = self.header_step(bit)?;
        }
        let end = self.body_len().map(|n| n + 15);
        if !self.is_fd() && self.run != 5 && end == Some(self.bits.len()) {
            let (body, crc) = self.bits.split_at(self.bits.len() - 15);
            let crc_ok = u32::from(crc15(body)) == number(crc);
            return Ok(Step::Done { crc_ok });
        }
        Ok(step)
    }

    fn header_step(&self, bit: bool) -> Result<Step, CanError> {
        if !self.is_fd() {
            return Ok(Step::More);
        }
        match (self.bits.len() - 1 - self.fdf_position(), self.fd) {
            // A node without CAN FD takes the recessive reserved bit as a form error.
            (0, None) => Err(CanError::Form),
            (1, Some(fd)) if bit && fd.exception => Ok(Step::Exception),
            (1, _) if bit => Err(CanError::Form),
            (2, _) if bit => Ok(Step::RateSwitch),
            _ => Ok(Step::More),
        }
    }

    fn push_fd_crc(&mut self, bit: bool) -> Result<Step, CanError> {
        let fixed = self.fixed.is_multiple_of(5);
        self.fixed += 1;
        let before = self.level;
        self.level = bit;
        if fixed {
            // An error in a fixed stuff bit counts as a form error.
            return if bit == before {
                Err(CanError::Form)
            } else {
                Ok(Step::More)
            };
        }
        self.sequence.push(bit);
        let iso = self.fd.is_some_and(|fd| fd.iso);
        let width = crc_width(self.data_len());
        let count_bits = if iso { 4 } else { 0 };
        if self.sequence.len() < count_bits + width as usize {
            return Ok(Step::More);
        }
        let (count, crc) = self.sequence.split_at(count_bits);
        let expected = crc_fd(self.raw.iter().chain(count).copied(), width, iso);
        let count_ok = !iso || number(count) == stuff_count(self.raw.len() - self.bits.len());
        Ok(Step::Done {
            crc_ok: count_ok && expected == number(crc),
        })
    }
}

fn number(bits: &[bool]) -> u32 {
    bits.iter().fold(0, |n, &b| n << 1 | u32::from(b))
}
