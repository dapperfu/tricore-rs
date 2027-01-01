//! CAN traffic as text, in the form of `candump -ta`, and for the DBC decoder.

use crate::dbc::{EXT_FLAG, Frame};
use aurix_kit::chip::Traffic;
use sim_board::{CanEntry, CanFormat};

/// `(1.234567)  can0  123   [2]  11 22`, stamped with virtual time.
pub fn text(traffic: &Traffic) -> String {
    let us = traffic.t / 1000;
    let stamp = format!("({}.{:06})  can0", us / 1_000_000, us % 1_000_000);
    let f = match &traffic.entry {
        CanEntry::Received(f) | CanEntry::Sent(f) => f,
        CanEntry::Error(e) => return format!("{stamp}  error frame: {e:?}"),
        CanEntry::BusOff => return format!("{stamp}  the node outside the board is bus-off"),
    };
    let id = match f.extended {
        true => format!("{:08X}", f.id),
        false => format!("{:03X}", f.id),
    };
    if f.remote {
        return format!("{stamp}  {id}   [{}]  remote request", f.dlc);
    }
    let bytes: Vec<String> = f.payload().iter().map(|b| format!("{b:02X}")).collect();
    let length = match f.format {
        CanFormat::Classic => format!(" [{}]", bytes.len()),
        CanFormat::Fd { .. } => format!("[{:02}]", bytes.len()),
    };
    format!("{stamp}  {id}  {length}  {}", bytes.join(" "))
}

/// The frame as the decoder wants it. Remote frames have no data to decode.
pub fn decodable(traffic: &Traffic) -> Option<Frame> {
    let (CanEntry::Received(f) | CanEntry::Sent(f)) = &traffic.entry else {
        return None;
    };
    (!f.remote).then(|| Frame {
        t: traffic.t as f64 / 1e9,
        id: f.id | if f.extended { EXT_FLAG } else { 0 },
        data: f.payload().to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_board::CanFrame;

    #[test]
    fn candump_lines() {
        let line = |id, extended, format, data: &[u8]| {
            let frame = CanFrame::new(id, extended, format, data).unwrap();
            let entry = CanEntry::Received(frame);
            text(&Traffic {
                t: 1_234_567_000,
                entry,
            })
        };
        let fd = CanFormat::Fd {
            iso: true,
            brs: true,
            esi: false,
        };
        let classic = CanFormat::Classic;
        assert_eq!(
            line(0x12, false, classic, &[0x11, 0xAB]),
            "(1.234567)  can0  012   [2]  11 AB"
        );
        assert_eq!(
            line(0x12, true, classic, &[]),
            "(1.234567)  can0  00000012   [0]  "
        );
        assert_eq!(
            line(0x100, false, fd, &[0xAA]),
            "(1.234567)  can0  100  [01]  AA"
        );
    }

    #[test]
    fn frames_for_the_decoder() {
        let mut frame = CanFrame::new(0x12, true, CanFormat::Classic, &[1, 2]).unwrap();
        let of = |frame| {
            decodable(&Traffic {
                t: 1_500_000_000,
                entry: CanEntry::Sent(frame),
            })
        };
        let f = of(frame).unwrap();
        assert_eq!((f.t, f.id, f.data), (1.5, 0x12 | EXT_FLAG, vec![1, 2]));
        frame.remote = true;
        assert!(of(frame).is_none());
    }
}
