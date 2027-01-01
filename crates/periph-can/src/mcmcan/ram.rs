//! Message RAM and the layout of its elements.

use super::layout::{bit, bits};
use crate::frame::{CanFormat, CanFrame};
use serde::{Deserialize, Serialize};

/// Data bytes for a code of RXESC and TXESC, as `IfxCan_DataFieldSize`.
pub fn data_size(code: u32) -> u32 {
    [8, 12, 16, 20, 24, 32, 48, 64][(code & 7) as usize]
}
/// Identifier, control word, then data.
pub const HEADER: u32 = 8;

/// An element lies outside the RAM of this module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutOfRam;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageRam(Vec<u8>);

impl MessageRam {
    pub fn new(size: u32) -> Self {
        MessageRam(vec![0; size as usize])
    }
    pub fn size(&self) -> u32 {
        self.0.len() as u32
    }
    pub fn clear(&mut self) {
        self.0.fill(0);
    }
    pub fn read(&self, at: u32, bytes: u32) -> Option<u32> {
        let at = at as usize;
        let data = self.0.get(at..at.checked_add(bytes as usize)?)?;
        Some(data.iter().rev().fold(0, |v, b| v << 8 | u32::from(*b)))
    }
    pub fn write(&mut self, at: u32, bytes: u32, value: u32) -> Option<()> {
        let at = at as usize;
        let data = self.0.get_mut(at..at.checked_add(bytes as usize)?)?;
        let value = value.to_le_bytes();
        data.iter_mut().zip(value).for_each(|(d, v)| *d = v);
        Some(())
    }
    pub fn word(&self, at: u32) -> Result<u32, OutOfRam> {
        self.read(at, 4).ok_or(OutOfRam)
    }
    pub fn set_word(&mut self, at: u32, value: u32) -> Result<(), OutOfRam> {
        self.write(at, 4, value).ok_or(OutOfRam)
    }

    /// Stores a received frame. Data beyond the element is dropped.
    pub fn store(&mut self, at: u32, size: u32, frame: &CanFrame, r1: u32) -> Result<(), OutOfRam> {
        self.set_word(at, first_word(frame))?;
        self.set_word(at + 4, r1 | control_word(frame))?;
        let len = frame.data_len().min(size as usize);
        // The RAM is written in words.
        let words = frame.data.as_chunks::<4>().0.iter();
        for (i, word) in words.take(len.div_ceil(4)).enumerate() {
            self.set_word(at + HEADER + 4 * i as u32, u32::from_le_bytes(*word))?;
        }
        Ok(())
    }
}

/// Word 0 of receive and event elements: ESI, XTD, RTR and the left-aligned identifier.
pub fn first_word(frame: &CanFrame) -> u32 {
    let id = if frame.extended {
        frame.id
    } else {
        frame.id << 18
    };
    let esi = matches!(frame.format, CanFormat::Fd { esi: true, .. });
    u32::from(esi) << 31
        | u32::from(frame.extended) << 30
        | u32::from(frame.remote) << 29
        | id & 0x1FFF_FFFF
}

/// FDF, BRS and DLC in word 1 of receive and event elements.
pub fn control_word(frame: &CanFrame) -> u32 {
    let brs = matches!(frame.format, CanFormat::Fd { brs: true, .. });
    u32::from(frame.is_fd()) << 21 | u32::from(brs) << 20 | u32::from(frame.dlc & 15) << 16
}

/// A transmit buffer element.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxElement {
    pub frame: CanFrame,
    /// Store an event after transmission.
    pub event: bool,
    pub marker: u8,
}

/// How a node may send CAN FD frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FdUse {
    pub iso: bool,
    pub brs: bool,
    pub error_passive: bool,
}

/// Reads a transmit buffer. Without `fd` the node sends classic frames only.
pub fn tx_element(
    ram: &MessageRam,
    at: u32,
    size: u32,
    fd: Option<FdUse>,
) -> Result<TxElement, OutOfRam> {
    let (t0, t1) = (ram.word(at)?, ram.word(at + 4)?);
    let extended = bit(t0, 30);
    let remote = bit(t0, 29);
    // A remote frame is always classic.
    let format = match fd {
        Some(fd) if bit(t1, 21) && !remote => CanFormat::Fd {
            iso: fd.iso,
            brs: fd.brs && bit(t1, 20),
            esi: fd.error_passive || bit(t0, 31),
        },
        _ => CanFormat::Classic,
    };
    let mut frame = CanFrame {
        id: if extended {
            bits(t0, 0, 29)
        } else {
            bits(t0, 18, 11)
        },
        extended,
        remote,
        format,
        dlc: bits(t1, 16, 4) as u8,
        ..Default::default()
    };
    let len = frame.data_len();
    for (i, byte) in frame.data.iter_mut().take(len).enumerate() {
        // Bytes that the element has no room for are sent as 0xCC.
        *byte = if (i as u32) < size {
            ram.read(at + HEADER + i as u32, 1).ok_or(OutOfRam)? as u8
        } else {
            0xCC
        };
    }
    Ok(TxElement {
        frame,
        event: bit(t1, 23),
        marker: bits(t1, 24, 8) as u8,
    })
}
