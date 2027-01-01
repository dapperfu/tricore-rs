//! Intel HEX and Motorola S-record files.
//!
//! Reference: Intel Hexadecimal Object File Format Specification, revision A (from own knowledge)
//! Reference: Motorola M68000 Family Programmer's Reference Manual, appendix C (from own knowledge)

use crate::image::{Block, Image, Load, LoadError, err};

/// The bytes of one record, with its line number for messages.
struct Record<'a> {
    line: usize,
    bytes: Vec<u8>,
    text: &'a [u8],
}

fn hex(text: &[u8]) -> Option<Vec<u8>> {
    let digit = |b: u8| char::from(b).to_digit(16).map(|d| d as u8);
    let (pairs, rest) = text.as_chunks::<2>();
    let pair = |[h, l]: &[u8; 2]| Some(digit(*h)? << 4 | digit(*l)?);
    rest.is_empty()
        .then(|| pairs.iter().map(pair).collect())
        .flatten()
}

fn big_endian(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0, |v, b| v << 8 | u32::from(*b))
}

/// Splits a file into records. `prefix` is the length of the part before the hex digits.
fn records(file: &[u8], prefix: usize) -> impl Iterator<Item = Load<Record<'_>>> {
    file.split(|b| *b == b'\n')
        .map(<[u8]>::trim_ascii)
        .enumerate()
        .filter(|(_, text)| !text.is_empty())
        .map(move |(i, text)| {
            let line = i + 1;
            match text.get(prefix..).and_then(hex) {
                Some(bytes) => Ok(Record { line, bytes, text }),
                None => err(format!("record {line} is not hexadecimal text")),
            }
        })
}

/// Collects data records. Consecutive ones are joined at once, so that a file with many short
/// records does not need one allocation each.
#[derive(Default)]
struct Blocks(Vec<Block>);

impl Blocks {
    fn push(&mut self, address: u32, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        match self.0.last_mut() {
            Some(b) if u64::from(b.address) + b.data.len() as u64 == u64::from(address) => {
                b.data.extend(data);
            }
            _ => self.0.push(Block {
                address,
                data: data.to_vec(),
            }),
        }
    }
}

#[derive(Clone, Copy)]
enum Base {
    /// Offsets wrap inside the 64 KiB segment.
    Segment(u32),
    Linear(u32),
}

pub(crate) fn intel_hex(file: &[u8]) -> Result<Image, LoadError> {
    let mut blocks = Blocks::default();
    let mut base = Base::Linear(0);
    let mut entry = None;
    let mut ended = false;
    for record in records(file, 1) {
        let Record { line, bytes, text } = record?;
        if !text.starts_with(b":") {
            return err(format!("record {line} does not start with ':'"));
        }
        if ended {
            return err(format!("record {line} follows the end record"));
        }
        let [len, high, low, kind, body @ .., _] = bytes.as_slice() else {
            return err(format!("record {line} is too short"));
        };
        if body.len() != usize::from(*len) {
            return err(format!(
                "record {line} has {} data bytes and announces {len}",
                body.len()
            ));
        }
        if bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b)) != 0 {
            return err(format!("the checksum of record {line} is wrong"));
        }
        let offset = u32::from(*high) << 8 | u32::from(*low);
        match (kind, body.len()) {
            (0, _) => match base {
                Base::Linear(base) => blocks.push(base | offset, body),
                Base::Segment(base) => {
                    let room = (0x1_0000 - offset as usize).min(body.len());
                    let (before, after) = body.split_at(room);
                    blocks.push(base + offset, before);
                    blocks.push(base, after);
                }
            },
            (1, 0) => ended = true,
            (2, 2) => base = Base::Segment(big_endian(body) << 4),
            (4, 2) => base = Base::Linear(big_endian(body) << 16),
            // CS:IP of an x86 processor.
            (3, 4) => {
                entry = Some((big_endian(&body[..2]) << 4).wrapping_add(big_endian(&body[2..])));
            }
            (5, 4) => entry = Some(big_endian(body)),
            (kind, len) => {
                return err(format!(
                    "record {line} has the unknown type {kind} with {len} data bytes"
                ));
            }
        }
    }
    if !ended {
        return err("the end record is missing, so the file is incomplete");
    }
    Image::new(entry, blocks.0)
}

pub(crate) fn s_record(file: &[u8]) -> Result<Image, LoadError> {
    let mut blocks = Blocks::default();
    let mut entry = None;
    let mut ended = false;
    let mut count = 0u32;
    for record in records(file, 2) {
        let Record { line, bytes, text } = record?;
        let [b'S', kind, ..] = text else {
            return err(format!("record {line} does not start with 'S'"));
        };
        if ended {
            return err(format!("record {line} follows the end record"));
        }
        let (Some(len), [_, body @ .., _]) = (bytes.first(), bytes.as_slice()) else {
            return err(format!("record {line} is too short"));
        };
        if usize::from(*len) != bytes.len() - 1 {
            return err(format!(
                "record {line} has {} bytes and announces {len}",
                bytes.len() - 1
            ));
        }
        if bytes.iter().fold(0u8, |s, b| s.wrapping_add(*b)) != 0xFF {
            return err(format!("the checksum of record {line} is wrong"));
        }
        let size = match kind {
            b'0' | b'1' | b'5' | b'9' => 2,
            b'2' | b'6' | b'8' => 3,
            b'3' | b'7' => 4,
            _ => {
                return err(format!(
                    "record {line} has the unknown type S{}",
                    char::from(*kind)
                ));
            }
        };
        let Some((address, data)) = body.split_at_checked(size) else {
            return err(format!("record {line} has no complete address"));
        };
        let address = big_endian(address);
        match kind {
            b'0' => {}
            b'1'..=b'3' => {
                blocks.push(address, data);
                count += 1;
            }
            b'5' | b'6' => {
                let mask = (1 << (8 * size)) - 1;
                if address != count & mask {
                    return err(format!(
                        "{count} data records, but record {line} announces {address}"
                    ));
                }
            }
            _ => {
                // Tools write zero when the program has no start address.
                entry = Some(address).filter(|a| *a != 0);
                ended = true;
            }
        }
    }
    if !ended {
        return err("the end record is missing, so the file is incomplete");
    }
    Image::new(entry, blocks.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn intel_hex_of_a_device() {
        // The record texts come from a TASKING build for the TC387, except the data record at
        // 0xA0000000. Its checksum is 0x100 - (4 + 1 + 2 + 3 + 4) = 0xF2.
        let image = intel_hex(
            b":02000004A0005A\r\n:0400000001020304F2\r\n:02000004AF400B\r\n\
              :1417E00000000000000000000000000000000000341221434B\r\n\
              :04000005A000000057\r\n:00000001FF\r\n",
        )
        .unwrap();
        assert_eq!(image.entry, Some(0xA000_0000));
        assert_eq!(image.bytes(0xA000_0000, 4), Some(&[1, 2, 3, 4][..]));
        assert_eq!(
            image.bytes(0xAF40_17F0, 4),
            Some(&[0x34, 0x12, 0x21, 0x43][..])
        );
        assert_eq!(image.blocks().len(), 2);
    }

    #[test]
    fn intel_hex_segments_wrap() {
        // Segment 0x1000 starts at 0x10000. Checksums: 02+02+10 = 14 -> EC,
        // 02+FF+FF+AA+BB = 365 -> 9B.
        let image = intel_hex(b":020000021000EC\n:02FFFF00AABB9B\n:00000001FF\n").unwrap();
        assert_eq!(image.bytes(0x1_FFFF, 1), Some(&[0xAA][..]));
        assert_eq!(image.bytes(0x1_0000, 1), Some(&[0xBB][..]));
    }

    #[test]
    fn s_records_of_all_sizes() {
        // Checksums are the complement of the byte sum.
        // S1: 04+10+00+11 = 25 -> DA. S2: 05+01+00+00+22 = 28 -> D7.
        // S3: 06+A0+00+00+10+33 = E9 -> 16. S5: 03+00+03 = 06 -> F9. S7: 05+A0+20 = C5 -> 3A.
        let image = s_record(
            b"S0030000FC\nS104100011DA\nS20501000022D7\nS306A00000103316\n\
              S5030003F9\nS705A00000203A\n",
        )
        .unwrap();
        assert_eq!(image.entry, Some(0xA000_0020));
        assert_eq!(image.bytes(0x1000, 1), Some(&[0x11][..]));
        assert_eq!(image.bytes(0x1_0000, 1), Some(&[0x22][..]));
        assert_eq!(image.bytes(0xA000_0010, 1), Some(&[0x33][..]));
    }

    #[test]
    fn damaged_records_are_refused() {
        for (text, why) in [
            (&b":00000001FE\n"[..], "checksum"),
            (b":0100000001FE\n", "end record is missing"),
            (b":0200000001FD\n", "announces"),
            (b":00000006FA\n", "unknown type"),
            (b":0000\n", "too short"),
            (b":zz\n", "hexadecimal"),
            (b":00000001FF\n:00000001FF\n", "follows"),
        ] {
            let e = intel_hex(text).unwrap_err();
            assert!(e.0.contains(why), "{e}");
        }
        for (text, why) in [
            (&b"S9030000FD\n"[..], "checksum"),
            (b"S104100011DA\n", "end record is missing"),
            (b"S105100011D9\n", "announces"),
            (b"S4030000FC\n", "unknown type"),
            (b"S5030001FB\n", "announces"),
            (b"S", "hexadecimal"),
            (b"S1", "too short"),
            (b"S102 1", "hexadecimal"),
            (b"S10210ED", "address"),
        ] {
            let e = s_record(text).unwrap_err();
            assert!(e.0.contains(why), "{e}");
        }
    }

    proptest! {
        #[test]
        fn arbitrary_records_do_not_panic(
            lines in prop::collection::vec((prop::collection::vec(any::<u8>(), 0..12), 0u8..10), 0..8),
        ) {
            let mut hex_file = vec![];
            let mut s_file = vec![];
            for (body, kind) in &lines {
                let text = |b: &[u8]| b.iter().map(|b| format!("{b:02X}")).collect::<String>();
                let mut r = vec![(body.len() as u8).saturating_sub(2)];
                r.extend(body);
                if let Some(k) = r.get_mut(3) { *k = kind % 6; }
                let sum = r.iter().fold(0u8, |s, b| s.wrapping_add(*b));
                hex_file.extend(format!(":{}{:02X}\n", text(&r), sum.wrapping_neg()).bytes());
                let mut r = vec![body.len() as u8 + 1];
                r.extend(body);
                let sum = r.iter().fold(0u8, |s, b| s.wrapping_add(*b));
                s_file.extend(format!("S{kind}{}{:02X}\n", text(&r), !sum).bytes());
            }
            hex_file.extend(b":00000001FF\n");
            let _ = intel_hex(&hex_file);
            let _ = s_record(&s_file);
        }
    }
}
