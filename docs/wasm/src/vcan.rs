//! `vcan0`, a CAN bus that exists only in this page: the board's CAN is on it, and so is the
//! page, which can send frames and shows all of them. tricore-rs carries the frames bit by bit.

use std::collections::{BTreeMap, VecDeque};

use sim_board::{CAN_NETWORK, CanEntry, CanFormat, CanFrame};

use aurix_kit::chip::{Chip, Traffic};
use crate::dbc::Dbc;

/// Lines kept before the oldest go.
const LINES: usize = 5000;
/// Frames kept for a listener that does not take them.
const WAITING: usize = 8192;
/// Frames of the page that may wait for the bus. Without a limit, they pile up when a program uses
/// another bit rate and nothing gets through.
const QUEUE: usize = 64;

/// A frame that was on the bus.
#[derive(Clone, Debug)]
pub struct Frame {
    /// Virtual time in ns.
    pub t: u64,
    pub id: u32,
    pub extended: bool,
    pub remote: bool,
    pub data: Vec<u8>,
}

/// A frame that the page sends again and again.
pub struct Repeat {
    pub text: String,
    pub period_ms: u32,
    frame: CanFrame,
    /// Virtual time in ns.
    next: u64,
}

#[derive(Default)]
pub struct Vcan {
    /// Everything on the bus in the `candump -ta` format, with the frame if it was one.
    pub log: Vec<(String, Option<Frame>)>,
    /// The latest frame of each identifier, extended or not.
    pub latest: BTreeMap<(u32, bool), Frame>,
    /// What the frames mean.
    pub dbc: Option<Dbc>,
    /// Frames of the board for the XCP client, once it listens.
    inbox: Option<VecDeque<Frame>>,
    /// Frames since the start, by sender.
    pub from_board: u64,
    pub from_page: u64,
    pub repeats: Vec<Repeat>,
}

/// A classical frame in the notation of `cansend`: `123#11.22`, `00000123#`, `123#R4`.
pub fn parse(text: &str) -> Result<CanFrame, String> {
    let (id, data) = text.trim().split_once('#').ok_or("write a frame as ID#DATA, such as 123#1122")?;
    let extended = match id.len() {
        3 => false,
        8 => true,
        _ => return Err("the ID has 3 hexadecimal digits, or 8 for an extended one".into()),
    };
    let limit = if extended { 0x1FFF_FFFF } else { 0x7FF };
    let hex = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    let id = Some(id).filter(|s| hex(s)).and_then(|s| u32::from_str_radix(s, 16).ok());
    let id = id.filter(|i| *i <= limit).ok_or(format!("the ID is hexadecimal, up to {limit:X}"))?;
    let (remote, data) = match data.strip_prefix(['R', 'r']) {
        Some("") => (true, vec![]),
        Some(n) => {
            let n: usize = n.parse().ok().filter(|n| *n <= 8).ok_or("a remote frame is ID#R0 to ID#R8")?;
            (true, vec![0; n])
        }
        None => {
            let digits: String = data.chars().filter(|c| *c != '.' && *c != ' ').collect();
            if !hex(&digits) || !digits.len().is_multiple_of(2) || digits.len() > 16 {
                return Err("the data is up to 8 bytes of two hexadecimal digits".into());
            }
            let byte = |i| u8::from_str_radix(&digits[i..i + 2], 16).unwrap_or(0);
            (false, (0..digits.len()).step_by(2).map(byte).collect())
        }
    };
    let frame = data_frame(id, extended, &data)?;
    Ok(CanFrame { remote, ..frame })
}

/// A classical data frame from the page.
pub fn data_frame(id: u32, extended: bool, data: &[u8]) -> Result<CanFrame, String> {
    CanFrame::new(id, extended, CanFormat::Classic, data).ok_or("no CAN frame has this form".into())
}

/// `(1.234567)  vcan0  123   [2]  11 22`, stamped with virtual time.
fn display(traffic: &Traffic) -> String {
    let us = traffic.t / 1000;
    let stamp = format!("({}.{:06})  vcan0", us / 1_000_000, us % 1_000_000);
    let f = match &traffic.entry {
        CanEntry::Received(f) | CanEntry::Sent(f) => f,
        CanEntry::Error(e) => return format!("{stamp}  error frame: {e:?}"),
        CanEntry::BusOff => return format!("{stamp}  the page is bus-off"),
    };
    let id = if f.extended { format!("{:08X}", f.id) } else { format!("{:03X}", f.id) };
    if f.remote {
        return format!("{stamp}  {id}   [{}]  remote request", f.dlc);
    }
    let bytes: Vec<_> = f.payload().iter().map(|b| format!("{b:02X}")).collect();
    let length = if f.is_fd() { format!("[{:02}]", bytes.len()) } else { format!(" [{}]", bytes.len()) };
    format!("{stamp}  {id}  {length}  {}", bytes.join(" "))
}

impl Vcan {
    /// Sends one frame now. It is on the bus as soon as the simulation runs.
    pub fn send(&mut self, chip: &mut Chip, frame: CanFrame) -> Result<(), String> {
        if chip.board.can_network(CAN_NETWORK).is_some_and(|bus| bus.pending() >= QUEUE) {
            return Err("vcan0: the last frames did not get through yet".into());
        }
        chip.send(frame).map_err(|e| format!("vcan0: {e}"))
    }

    /// Sends a frame every `period_ms` of virtual time from `now` (ns) on.
    pub fn repeat(&mut self, text: &str, period_ms: u32, now: u64) -> Result<(), String> {
        self.repeats.push(Repeat {
            frame: parse(text)?,
            text: text.trim().into(),
            period_ms: period_ms.max(1),
            next: now,
        });
        Ok(())
    }

    /// Puts the repeated frames that are due on the bus.
    pub fn schedule(&mut self, chip: &mut Chip) {
        for i in 0..self.repeats.len() {
            let r = &mut self.repeats[i];
            if r.next <= chip.now() {
                r.next += u64::from(r.period_ms) * 1_000_000;
                let frame = r.frame;
                // One that does not get through is left out, and the next one tries again.
                let _ = self.send(chip, frame);
            }
        }
    }

    /// Takes the frames that have passed over the bus.
    pub fn collect(&mut self, chip: &mut Chip) {
        for traffic in chip.traffic() {
            let mut line = display(&traffic);
            let (f, own) = match &traffic.entry {
                CanEntry::Received(f) => (Some(f), false),
                CanEntry::Sent(f) => (Some(f), true),
                _ => (None, false),
            };
            if self.log.len() >= LINES {
                self.log.drain(..LINES / 10);
            }
            let Some(f) = f else {
                self.log.push((line, None));
                continue;
            };
            let f = Frame { t: traffic.t, id: f.id, extended: f.extended, remote: f.remote, data: f.payload().to_vec() };
            *(if own { &mut self.from_page } else { &mut self.from_board }) += 1;
            if own {
                line += "   (page)";
            }
            if let Some(inbox) = self.inbox.as_mut().filter(|i| !own && i.len() < WAITING) {
                inbox.push_back(f.clone());
            }
            if !f.remote {
                self.latest.insert((f.id, f.extended), f.clone());
            }
            self.log.push((line, Some(f)));
        }
    }

    /// Keeps the frames of the board from now on for [`Self::received`].
    pub fn listen(&mut self) {
        self.inbox = Some(VecDeque::new());
    }

    pub fn received(&mut self) -> Option<Frame> {
        self.inbox.as_mut()?.pop_front()
    }

    /// What a frame says, by the DBC: `NAME: Signal=1 V, …`.
    pub fn meaning(&self, f: &Frame) -> Option<String> {
        let m = self.dbc.as_ref()?.message_of(f.id, f.extended)?;
        let values = if f.remote { vec![] } else { m.decode(&f.data) };
        let values: Vec<_> = values
            .iter()
            .map(|(s, v)| if s.unit.is_empty() { format!("{}={v}", s.name) } else { format!("{}={v} {}", s.name, s.unit) })
            .collect();
        Some(if values.is_empty() { m.name.clone() } else { format!("{}: {}", m.name, values.join(", ")) })
    }

    /// Virtual time starts again: the repeated frames too.
    pub fn restart(&mut self) {
        self.log.clear();
        self.latest.clear();
        self.inbox = None;
        (self.from_board, self.from_page) = (0, 0);
        for r in &mut self.repeats {
            r.next = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cansend_notation() {
        let f = parse(" 123#DE.ad.00 ").unwrap();
        assert_eq!((f.id, f.extended, f.remote, f.payload()), (0x123, false, false, &[0xDE, 0xAD, 0][..]));
        let f = parse("00000123#").unwrap();
        assert_eq!((f.id, f.extended, f.payload().len()), (0x123, true, 0));
        let f = parse("7FF#R8").unwrap();
        assert_eq!((f.remote, f.dlc), (true, 8));
        for bad in ["", "123", "12#00", "800#00", "FFFFFFFF#", "+12#00", "123#0", "123#zz", "123#é1", "123#001122334455667788", "123#R9"] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn candump_lines() {
        let line = |id, extended, format, data: &[u8]| {
            let entry = CanEntry::Received(CanFrame::new(id, extended, format, data).unwrap());
            display(&Traffic { t: 1_234_567_000, entry })
        };
        let fd = CanFormat::Fd { iso: true, brs: true, esi: false };
        assert_eq!(line(0x12, false, CanFormat::Classic, &[0x11, 0xAB]), "(1.234567)  vcan0  012   [2]  11 AB");
        assert_eq!(line(0x12, true, CanFormat::Classic, &[]), "(1.234567)  vcan0  00000012   [0]  ");
        assert_eq!(line(0x100, false, fd, &[0xAA]), "(1.234567)  vcan0  100  [01]  AA");
    }
}
