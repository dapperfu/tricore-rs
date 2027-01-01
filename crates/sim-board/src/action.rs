//! What a user can do to a board from outside, and how it is written.

use crate::quantity::parse_volts;
use periph_can::{CanFormat, CanFrame};
use serde::{Deserialize, Serialize};
use sim_nets::Drive;
use std::fmt;
use std::str::FromStr;

/// What is connected to a pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stimulus {
    /// Nothing.
    Open,
    Low,
    High,
    /// A source, in microvolts.
    Volts(i64),
    /// A resistor of a few kiloohms.
    PullUp,
    PullDown,
}

impl Stimulus {
    pub(crate) fn drive(self) -> Drive {
        match self {
            Stimulus::Open => Drive::Released,
            Stimulus::Low => Drive::strong(false),
            Stimulus::High => Drive::strong(true),
            Stimulus::Volts(uv) => Drive::analog(uv),
            Stimulus::PullUp => Drive::resistor(true),
            Stimulus::PullDown => Drive::resistor(false),
        }
    }
}

impl FromStr for Stimulus {
    type Err = String;
    /// A plain `0` or `1` is a level, because that is what most pads get. `1V` and `1.0` are
    /// voltages.
    fn from_str(text: &str) -> Result<Self, String> {
        Ok(match text {
            "0" | "low" => Stimulus::Low,
            "1" | "high" => Stimulus::High,
            "z" | "Z" | "open" => Stimulus::Open,
            "up" => Stimulus::PullUp,
            "down" => Stimulus::PullDown,
            _ if text.contains(['.', 'V']) => {
                Stimulus::Volts(parse_volts(text).ok_or_else(|| bad_stimulus(text))?)
            }
            _ => return Err(bad_stimulus(text)),
        })
    }
}

fn bad_stimulus(text: &str) -> String {
    format!("`{text}` is not 0, 1, z, up, down or a voltage such as 1.65V")
}

/// A defect at one pad.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PadFault {
    /// The output of the pad keeps this level, whatever the chip wants.
    Stuck(bool),
    /// The pin has no contact to the board.
    Open,
    /// The output has lost its strength: a healthy output wins against it.
    Weak,
    /// Solder bridge to ground (false) or to the supply (true).
    Rail(bool),
    /// Solder bridge to another pad.
    Short(String),
}

impl FromStr for PadFault {
    type Err = String;
    fn from_str(text: &str) -> Result<Self, String> {
        Ok(match text {
            "stuck0" => PadFault::Stuck(false),
            "stuck1" => PadFault::Stuck(true),
            "open" => PadFault::Open,
            "weak" => PadFault::Weak,
            "short:GND" => PadFault::Rail(false),
            "short:VDD" => PadFault::Rail(true),
            _ => match text.strip_prefix("short:") {
                Some(pad) if !pad.is_empty() => PadFault::Short(pad.to_owned()),
                _ => {
                    return Err(format!(
                        "`{text}` is not stuck0, stuck1, open, weak, short:GND, short:VDD or short:PAD"
                    ));
                }
            },
        })
    }
}

impl fmt::Display for PadFault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PadFault::Stuck(high) => write!(f, "stuck{}", u8::from(*high)),
            PadFault::Open => f.write_str("open"),
            PadFault::Weak => f.write_str("weak"),
            PadFault::Rail(false) => f.write_str("short:GND"),
            PadFault::Rail(true) => f.write_str("short:VDD"),
            PadFault::Short(pad) => write!(f, "short:{pad}"),
        }
    }
}

/// One step of a user. Names are those of [`crate::Board::resolve`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
    Press(String),
    Release(String),
    Set(String, Stimulus),
    Fault(String, PadFault),
    /// Removes all faults of a pad.
    Repair(String),
    /// Joins two pads with a wire, or removes the wire.
    Wire(String, String, bool),
    Uart(Vec<u8>),
    /// A frame of the outside node on a CAN network, or on the default one.
    Can(Option<String>, CanFrame),
    /// Power-on reset.
    Reset,
}

/// Reads a CAN frame in the notation of `cansend`: `123#1122`, `1ABCDEF0#` with a 29-bit
/// identifier of 8 digits, `123#R` for a remote frame, `123##1<data>` for CAN FD, where bit 0 of
/// the digit switches the bit rate.
pub fn parse_frame(text: &str) -> Result<CanFrame, String> {
    let wrong = || format!("`{text}` is not a CAN frame such as 123#DEADBEEF");
    let (id, data) = text.split_once('#').ok_or_else(wrong)?;
    let extended = match id.len() {
        1..=3 => false,
        8 => true,
        _ => return Err(wrong()),
    };
    let id = hex(id).ok_or_else(wrong)?;
    let (format, data) = match data.strip_prefix('#') {
        Some(fd) => {
            let (flags, data) = fd.split_at_checked(1).ok_or_else(wrong)?;
            let flags = hex(flags).ok_or_else(wrong)?;
            let format = CanFormat::Fd {
                iso: true,
                brs: flags & 1 != 0,
                esi: flags & 2 != 0,
            };
            (format, data)
        }
        None => (CanFormat::Classic, data),
    };
    let remote = data == "R" && format == CanFormat::Classic;
    let bytes = if remote {
        Vec::new()
    } else {
        parse_bytes(data).ok_or_else(wrong)?
    };
    let frame = CanFrame::new(id, extended, format, &bytes);
    let frame = frame.ok_or_else(|| format!("`{text}`: no CAN frame has this id or length"))?;
    Ok(CanFrame { remote, ..frame })
}

/// The notation of [`parse_frame`].
pub fn frame_text(frame: &CanFrame) -> String {
    let id = if frame.extended {
        format!("{:08X}", frame.id)
    } else {
        format!("{:03X}", frame.id)
    };
    let flags = match frame.format {
        CanFormat::Classic => String::new(),
        CanFormat::Fd { brs, esi, .. } => format!("#{}", u8::from(brs) | u8::from(esi) << 1),
    };
    let data = if frame.remote {
        "R".to_owned()
    } else {
        frame.payload().iter().map(|b| format!("{b:02X}")).collect()
    };
    format!("{id}#{flags}{data}")
}

fn hex(text: &str) -> Option<u32> {
    let digits = text.bytes().all(|b| b.is_ascii_hexdigit());
    digits.then(|| u32::from_str_radix(text, 16).ok())?
}

/// Bytes from pairs of hexadecimal digits.
pub fn parse_bytes(text: &str) -> Option<Vec<u8>> {
    let (pairs, rest) = text.as_bytes().as_chunks::<2>();
    let byte = |pair: &[u8; 2]| hex(std::str::from_utf8(pair).ok()?).map(|v| v as u8);
    rest.is_empty().then(|| pairs.iter().map(byte).collect())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_digit_is_a_level_and_a_decimal_is_a_voltage() {
        assert_eq!("1".parse(), Ok(Stimulus::High));
        assert_eq!("1.0".parse(), Ok(Stimulus::Volts(1_000_000)));
        assert_eq!("500mV".parse(), Ok(Stimulus::Volts(500_000)));
        for text in ["2", "", "x", "V"] {
            assert!(text.parse::<Stimulus>().is_err(), "{text}");
        }
    }

    #[test]
    fn faults_read_as_they_are_written() {
        for text in [
            "stuck0",
            "stuck1",
            "open",
            "weak",
            "short:GND",
            "short:VDD",
            "short:P00.6",
        ] {
            assert_eq!(text.parse::<PadFault>().unwrap().to_string(), text);
        }
        assert!("short:".parse::<PadFault>().is_err());
    }

    #[test]
    fn frames_read_as_they_are_written() {
        for text in ["123#", "777#C0CAC01A", "1ABCDEF0#00", "123#R", "123##3AB"] {
            assert_eq!(frame_text(&parse_frame(text).unwrap()), text);
        }
        for text in [
            "123",
            "800#",
            "1234#",
            "123#1",
            "123#+1",
            "123#112233445566778899",
            "123##",
        ] {
            assert!(parse_frame(text).is_err(), "{text}");
        }
    }
}
