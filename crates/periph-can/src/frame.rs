//! CAN frames and their bits on the wire.

use crate::crc::{crc_fd, crc15};
use serde::{Deserialize, Serialize};

pub const MAX_DATA: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CanFormat {
    #[default]
    Classic,
    /// CAN FD.
    Fd {
        /// ISO 11898-1 format, with a stuff count. The original Bosch format has none.
        iso: bool,
        /// Bit rate switch: the data phase runs at the data bit rate.
        brs: bool,
        /// Error state indicator: the sender is error-passive.
        esi: bool,
    },
}

/// A CAN data or remote frame in classic or CAN FD format.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CanFrame {
    /// 11-bit or 29-bit identifier, right-aligned.
    pub id: u32,
    pub extended: bool,
    /// Classic format only.
    pub remote: bool,
    pub format: CanFormat,
    /// Data length code as sent. In classic format, values above 8 still carry 8 data bytes.
    pub dlc: u8,
    #[serde(with = "halves")]
    pub data: [u8; MAX_DATA],
}

/// Serde implements arrays up to 32 elements.
mod halves {
    use super::MAX_DATA;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    type Halves = [[u8; MAX_DATA / 2]; 2];

    pub fn serialize<S: Serializer>(data: &[u8; MAX_DATA], s: S) -> Result<S::Ok, S::Error> {
        let mut halves = Halves::default();
        halves.as_flattened_mut().copy_from_slice(data);
        halves.serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; MAX_DATA], D::Error> {
        let mut data = [0; MAX_DATA];
        data.copy_from_slice(Halves::deserialize(d)?.as_flattened());
        Ok(data)
    }
}

impl Default for CanFrame {
    fn default() -> Self {
        CanFrame {
            id: 0,
            extended: false,
            remote: false,
            format: CanFormat::Classic,
            dlc: 0,
            data: [0; MAX_DATA],
        }
    }
}

/// Data bytes of a CAN FD length code, as in `IfxCan_Node_getDataLengthInBytes`.
pub fn fd_len(dlc: u8) -> usize {
    match dlc {
        0..=8 => dlc.into(),
        9..=12 => 4 * (usize::from(dlc) - 6),
        _ => 16 * (usize::from(dlc.min(15)) - 11),
    }
}

/// The bits of a frame from SOF to the end of the CRC field, stuff bits included. `true` is
/// recessive. The CRC delimiter, the ACK slot and the end of frame follow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireBits {
    pub bits: Vec<bool>,
    /// Position of the BRS bit of a CAN FD frame. The dominant bit before it is the `res` bit.
    pub brs: Option<usize>,
}

impl CanFrame {
    /// A data frame. `None` when the identifier does not fit, or when no length code of the
    /// format stands for the length of the payload.
    pub fn new(id: u32, extended: bool, format: CanFormat, payload: &[u8]) -> Option<Self> {
        let limit = if extended { 1 << 29 } else { 1 << 11 };
        if id >= limit {
            return None;
        }
        let last = if format == CanFormat::Classic { 8 } else { 15 };
        let dlc = (0..=last).find(|&dlc| fd_len(dlc) == payload.len())?;
        let mut data = [0; MAX_DATA];
        data.iter_mut().zip(payload).for_each(|(d, p)| *d = *p);
        Some(CanFrame {
            id,
            extended,
            remote: false,
            format,
            dlc,
            data,
        })
    }

    pub fn is_fd(&self) -> bool {
        self.format != CanFormat::Classic
    }

    pub fn data_len(&self) -> usize {
        data_len(self.format, self.remote, self.dlc)
    }

    pub fn payload(&self) -> &[u8] {
        self.data.get(..self.data_len()).unwrap_or(&self.data)
    }

    /// Order of two frames in arbitration: the lower value wins.
    pub fn arbitration_key(&self) -> u32 {
        // Base identifier, RTR or SRR, IDE, identifier extension, RTR of an extended frame.
        let remote = u32::from(self.remote && !self.is_fd());
        if self.extended {
            let (base, low) = (self.id >> 18 & 0x7FF, self.id & 0x3_FFFF);
            base << 21 | 0b11 << 19 | low << 1 | remote
        } else {
            (self.id & 0x7FF) << 21 | remote << 20
        }
    }

    /// Unstuffed bits from SOF to the end of the data field.
    fn body(&self) -> Vec<bool> {
        let mut b = Vec::with_capacity(41 + 8 * self.data_len());
        push(&mut b, 0, 1);
        if self.extended {
            push(&mut b, self.id >> 18, 11);
            push(&mut b, 0b11, 2); // SRR, IDE
            push(&mut b, self.id, 18);
        } else {
            push(&mut b, self.id, 11);
        }
        // RTR in classic format, the dominant RRS in CAN FD.
        push(&mut b, u32::from(self.remote && !self.is_fd()), 1);
        if !self.extended {
            push(&mut b, 0, 1); // IDE
        }
        match self.format {
            CanFormat::Classic => push(&mut b, 0, if self.extended { 2 } else { 1 }),
            CanFormat::Fd { brs, esi, .. } => {
                push(&mut b, 0b10, 2); // FDF, res
                push(&mut b, u32::from(brs), 1);
                push(&mut b, u32::from(esi), 1);
            }
        }
        push(&mut b, self.dlc.into(), 4);
        for byte in self.payload() {
            push(&mut b, u32::from(*byte), 8);
        }
        b
    }

    /// Encodes the frame for the wire.
    ///
    /// Purpose: The one place that defines what a transmitter sends, for the MCMCAN model and for
    /// bus participants outside the chip.
    /// Rationale: CAN FD sends no dynamic stuff bit after the last data bit, because a fixed stuff
    /// bit follows there anyway.
    /// Assumptions: ISO 11898-1:2015 is not available locally. The stuff count (Gray code and
    /// parity, first in the CRC field) comes from knowledge of that standard.
    /// Requirements: None
    /// Plans: 77@plans/20270101_013114_tricore-emulator-parallel-build.md
    /// Reference: MPC5748G Reference Manual Rev. 7.1, 43.5.9.1 and 43.5.9.2, as cited by e200-rs
    pub fn encode(&self) -> WireBits {
        let mut body = self.body();
        let CanFormat::Fd { iso, .. } = self.format else {
            let crc = crc15(&body);
            push(&mut body, crc.into(), 15);
            return WireBits {
                bits: stuff(&body),
                brs: None,
            };
        };
        let header = if self.extended { 35 } else { 16 };
        let brs = stuff(body.get(..header).unwrap_or(&body)).len();
        let unstuffed = body.len();
        let last = body.pop();
        let mut bits = stuff(&body);
        bits.extend(last);

        let mut sequence = Vec::with_capacity(25);
        if iso {
            push(&mut sequence, stuff_count(bits.len() - unstuffed), 4);
        }
        let width = crc_width(self.data_len());
        let crc = crc_fd(bits.iter().chain(&sequence).copied(), width, iso);
        push(&mut sequence, crc, width);
        for (i, bit) in sequence.into_iter().enumerate() {
            if i % 4 == 0 {
                bits.push(bits.last() == Some(&false));
            }
            bits.push(bit);
        }
        WireBits {
            bits,
            brs: Some(brs),
        }
    }
}

/// CRC width of a CAN FD frame.
pub(crate) fn crc_width(data_len: usize) -> u32 {
    if data_len <= 16 { 17 } else { 21 }
}

/// Number of dynamic stuff bits modulo 8 in Gray code, then a bit for even parity.
pub(crate) fn stuff_count(stuff_bits: usize) -> u32 {
    let n = (stuff_bits % 8) as u32;
    let gray = n ^ (n >> 1);
    gray << 1 | gray.count_ones() & 1
}

fn push(bits: &mut Vec<bool>, value: u32, count: u32) {
    bits.extend((0..count).rev().map(|i| (value >> i) & 1 != 0));
}

/// Inserts a complementary bit after five equal bits. Stuff bits count for the next run.
pub fn stuff(bits: &[bool]) -> Vec<bool> {
    let mut out = Vec::with_capacity(bits.len() + bits.len() / 4);
    let mut run = 0;
    for &bit in bits {
        run = if out.last() == Some(&bit) { run + 1 } else { 1 };
        out.push(bit);
        if run == 5 {
            out.push(!bit);
            run = 1;
        }
    }
    out
}

/// Data bytes of a frame with these header fields.
pub(crate) fn data_len(format: CanFormat, remote: bool, dlc: u8) -> usize {
    if remote {
        0
    } else if format != CanFormat::Classic {
        fd_len(dlc)
    } else {
        usize::from(dlc.min(8))
    }
}
