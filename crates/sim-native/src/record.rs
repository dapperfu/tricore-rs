//! Recordings of the frames that came in from the host: one JSON object per line.

use serde::{Deserialize, Serialize};
use sim_board::{Action, Board, CanFormat, CanFrame, CanNode};
use sim_kernel::SimTime;
use std::io::{self, BufRead};

/// One line of a recording.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Recorded {
    /// A host interface joined the network. It acknowledges frames, so a replay needs it even if
    /// no frame came in.
    Joined {
        network: String,
        node: CanNode,
    },
    Frame {
        network: String,
        frame: Frame,
    },
}

fn is_false(v: &bool) -> bool {
    !v
}

/// A frame in the notation of the e200-rs recordings.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    /// Picoseconds, as text because JSON numbers lose digits.
    time: String,
    id: u32,
    #[serde(default, skip_serializing_if = "is_false")]
    extended: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    remote: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    fd: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    brs: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    esi: bool,
    /// Hexadecimal. A remote frame has as many zero bytes as it asks for.
    data: String,
    source: String,
}

impl Frame {
    pub fn new(time: SimTime, f: &CanFrame) -> Self {
        let (fd, brs, esi) = match f.format {
            CanFormat::Classic => (false, false, false),
            CanFormat::Fd { brs, esi, .. } => (true, brs, esi),
        };
        let data = match f.remote {
            true => "00".repeat(f.dlc.min(8).into()),
            false => f.payload().iter().map(|b| format!("{b:02x}")).collect(),
        };
        Frame {
            time: time.0.to_string(),
            id: f.id,
            extended: f.extended,
            remote: f.remote,
            fd,
            brs,
            esi,
            data,
            source: "external".to_owned(),
        }
    }

    fn read(&self) -> Option<(SimTime, CanFrame)> {
        let time = self.time.parse().ok()?;
        let digits = self.data.as_bytes();
        let byte = |pair: &[u8]| {
            // from_str_radix would accept a sign.
            let plain = pair.iter().all(u8::is_ascii_hexdigit);
            let text = std::str::from_utf8(pair).ok().filter(|_| plain)?;
            u8::from_str_radix(text, 16).ok()
        };
        let bytes: Option<Vec<u8>> = digits.chunks(2).map(byte).collect();
        let bytes = bytes.filter(|_| digits.len().is_multiple_of(2))?;
        let format = match self.fd {
            true => CanFormat::Fd {
                iso: true,
                brs: self.brs,
                esi: self.esi,
            },
            false => CanFormat::Classic,
        };
        if self.remote && self.fd {
            return None;
        }
        let mut frame = CanFrame::new(self.id, self.extended, format, &bytes)?;
        frame.remote = self.remote;
        Some((SimTime(time), frame))
    }
}

/// Joins the networks of a recording and schedules its frames. All of it is checked before the
/// first frame is scheduled. Returns the number of frames.
///
/// Purpose: Repeat a run with a live bus exactly.
/// Requirements: None
/// Plans: 36@plans/20270101_023010_examples-gcc-socketcan-dbc.md
pub fn replay(board: &mut Board, recording: impl BufRead) -> io::Result<usize> {
    let bad = |n: usize, e: String| {
        io::Error::new(io::ErrorKind::InvalidData, format!("line {}: {e}", n + 1))
    };
    let mut frames = Vec::new();
    let mut last = board.now();
    for (n, line) in recording.lines().enumerate() {
        let line: Recorded = serde_json::from_str(&line?).map_err(|e| bad(n, e.to_string()))?;
        let (network, frame) = match line {
            Recorded::Joined { network, node } => {
                let joined = board.join_can(Some(&network), node);
                joined.map_err(|e| bad(n, e))?;
                continue;
            }
            Recorded::Frame { network, frame } => (network, frame),
        };
        let read = frame.read();
        let (time, frame) = read.ok_or_else(|| bad(n, "not a valid CAN frame".to_owned()))?;
        if time < last {
            return Err(bad(n, "earlier than the line before".to_owned()));
        }
        last = time;
        let bus = board.can_network(&network);
        let bus = bus.ok_or_else(|| bad(n, format!("no CAN network `{network}`")))?;
        bus.accepts(&frame).map_err(|e| bad(n, e))?;
        frames.push((n, time, Action::Can(Some(network), frame)));
    }
    let count = frames.len();
    for (n, time, action) in frames {
        board.schedule(time, action).map_err(|e| bad(n, e))?;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_written_and_read() {
        let fd = CanFormat::Fd {
            iso: true,
            brs: true,
            esi: false,
        };
        let mut remote = CanFrame::new(1, false, CanFormat::Classic, &[0; 5]).unwrap();
        remote.remote = true;
        for f in [
            CanFrame::new(0x7FF, false, CanFormat::Classic, &[1, 0xAB]).unwrap(),
            CanFrame::new(0x12, true, fd, &[7; 64]).unwrap(),
            remote,
        ] {
            let line = serde_json::to_string(&Frame::new(SimTime(u64::MAX), &f)).unwrap();
            let read: Frame = serde_json::from_str(&line).unwrap();
            assert_eq!(read.read(), Some((SimTime(u64::MAX), f)), "{line}");
        }
    }

    #[test]
    fn wrong_frames_are_refused() {
        let f = CanFrame::new(1, false, CanFormat::Classic, &[1, 2]).unwrap();
        let good = Frame::new(SimTime(1), &f);
        for bad in [
            Frame {
                id: 0x800,
                ..good.clone()
            },
            Frame {
                data: "0".into(),
                ..good.clone()
            },
            Frame {
                data: "+1".into(),
                ..good.clone()
            },
            Frame {
                data: "00".repeat(9),
                ..good.clone()
            },
            Frame {
                time: "-1".into(),
                ..good.clone()
            },
            Frame {
                fd: true,
                remote: true,
                ..good
            },
        ] {
            assert_eq!(bad.read(), None, "{bad:?}");
        }
    }
}
