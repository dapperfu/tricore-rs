//! Framing of the GDB remote serial protocol.
//!
//! Reference: Debugging with GDB, appendix "GDB Remote Serial Protocol", section Overview

/// The largest packet body, in both directions.
pub const MAX_PACKET: usize = 0x4000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Packet(Vec<u8>),
    Interrupt,
    Ack,
    Nak,
    /// A packet that is damaged or too long.
    Damaged,
}

#[derive(Clone, Copy, Debug, Default)]
enum State {
    #[default]
    Idle,
    Body,
    /// The first checksum digit is next, then the second one after this digit.
    Check(Option<u8>),
}

/// Splits a byte stream into packets.
#[derive(Clone, Debug, Default)]
pub struct Framer {
    state: State,
    body: Vec<u8>,
    sum: u8,
    too_long: bool,
    /// Without acknowledgments the stream is reliable and checksums are not compared.
    pub ignore_checksum: bool,
}

pub fn digit(b: u8) -> Option<u8> {
    char::from(b).to_digit(16).map(|d| d as u8)
}

impl Framer {
    pub fn push(&mut self, b: u8) -> Option<Input> {
        match (self.state, b) {
            (State::Idle, 3) => return Some(Input::Interrupt),
            (State::Idle, b'+') => return Some(Input::Ack),
            (State::Idle, b'-') => return Some(Input::Nak),
            // A `$` inside a packet is always escaped, so this one starts over.
            (State::Idle | State::Body, b'$') => {
                *self = Framer {
                    state: State::Body,
                    ignore_checksum: self.ignore_checksum,
                    ..Default::default()
                };
            }
            (State::Idle, _) => {}
            (State::Body, b'#') => self.state = State::Check(None),
            (State::Body, _) => {
                self.sum = self.sum.wrapping_add(b);
                if self.body.len() < MAX_PACKET {
                    self.body.push(b);
                } else {
                    self.too_long = true;
                }
            }
            (State::Check(None), _) => self.state = State::Check(Some(b)),
            (State::Check(Some(high)), _) => {
                self.state = State::Idle;
                let sum = digit(high).zip(digit(b)).map(|(h, l)| h << 4 | l);
                let good = !self.too_long && (self.ignore_checksum || sum == Some(self.sum));
                let body = good.then(|| decode(&self.body)).flatten();
                return Some(body.map_or(Input::Damaged, Input::Packet));
            }
        }
        None
    }
}

/// Resolves escapes and run lengths.
///
/// Constraints: GDB sends `*` unescaped in the binary data of `X`, so that packet has no run
/// lengths.
fn decode(raw: &[u8]) -> Option<Vec<u8>> {
    let runs = raw.first() != Some(&b'X');
    let mut out: Vec<u8> = Vec::with_capacity(raw.len());
    let mut bytes = raw.iter().copied();
    while let Some(b) = bytes.next() {
        match b {
            b'}' => out.push(bytes.next()? ^ 0x20),
            b'*' if runs => {
                let count = bytes
                    .next()?
                    .checked_sub(29)
                    .filter(|n| (3..98).contains(n))?;
                let last = *out.last()?;
                out.resize(out.len() + usize::from(count), last);
            }
            _ => out.push(b),
        }
        if out.len() > MAX_PACKET {
            return None;
        }
    }
    Some(out)
}

/// Appends `body` as a packet. Bytes with a meaning in the framing are escaped.
pub fn encode(body: &[u8], out: &mut Vec<u8>) {
    out.push(b'$');
    let mut sum = 0u8;
    let mut put = |b: u8| {
        sum = sum.wrapping_add(b);
        out.push(b);
    };
    for b in body {
        if matches!(b, b'#' | b'$' | b'}' | b'*') {
            put(b'}');
            put(b ^ 0x20);
        } else {
            put(*b);
        }
    }
    out.extend(format!("#{sum:02x}").bytes());
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn from_hex(text: &[u8]) -> Option<Vec<u8>> {
    let (pairs, rest) = text.as_chunks::<2>();
    let decode = |[h, l]: &[u8; 2]| Some(digit(*h)? << 4 | digit(*l)?);
    rest.is_empty()
        .then(|| pairs.iter().map(decode).collect())
        .flatten()
}

/// Parses a whole field as a hexadecimal number.
pub fn number(text: &[u8]) -> Option<u32> {
    if text.is_empty() || text.len() > 16 {
        return None;
    }
    let value = text
        .iter()
        .try_fold(0u64, |v, b| Some(v << 4 | u64::from(digit(*b)?)))?;
    u32::try_from(value).ok()
}

/// Splits at the first `separator`.
pub fn split(text: &[u8], separator: u8) -> Option<(&[u8], &[u8])> {
    let at = text.iter().position(|b| *b == separator)?;
    Some((&text[..at], &text[at + 1..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(bytes: &[u8]) -> Vec<Input> {
        let mut f = Framer::default();
        bytes.iter().filter_map(|b| f.push(*b)).collect()
    }
    fn packet(body: &[u8]) -> Input {
        Input::Packet(body.to_vec())
    }

    #[test]
    fn framing_follows_the_manual() {
        assert_eq!(feed(b"$OK#9a"), [packet(b"OK")]);
        assert_eq!(
            feed(b"+$OK#9A-\x03"),
            [Input::Ack, packet(b"OK"), Input::Nak, Input::Interrupt]
        );
        assert_eq!(feed(b"$OK#9b"), [Input::Damaged]);
        assert_eq!(feed(b"$OK#zz"), [Input::Damaged]);
        assert_eq!(feed(b"$#00"), [packet(b"")]);
        // The interrupt byte inside a packet is data. A new `$` drops the packet before it.
        assert_eq!(feed(b"$\x03#03"), [packet(b"\x03")]);
        assert_eq!(feed(b"$abc$OK#9a"), [packet(b"OK")]);
        // The manual's example: "0* " means "0000". 0x30 + 0x2A + 0x20 = 0x7A.
        assert_eq!(feed(b"$0* #7a"), [packet(b"0000")]);
        // `}` with 0x03 stands for `#`. 0x7D + 0x03 = 0x80.
        assert_eq!(feed(b"$}\x03#80"), [packet(b"#")]);
        for bad in [&b"$* #4a"[..], b"$0*#5a", b"$}#7d", b"$0*\x1f#79"] {
            assert_eq!(feed(bad), [Input::Damaged], "{bad:?}");
        }
        // Binary data keeps its asterisk. 0x58 + 0x2A = 0x82.
        assert_eq!(feed(b"$X*#82"), [packet(b"X*")]);
    }

    #[test]
    fn long_packets_are_refused() {
        let mut f = vec![b'$'];
        f.resize(MAX_PACKET + 1, b'a');
        let sum = |f: &[u8]| f[1..].iter().fold(0u8, |s, b| s.wrapping_add(*b));
        let close = |f: &[u8]| [f, format!("#{:02x}", sum(f)).as_bytes()].concat();
        assert!(matches!(feed(&close(&f))[..], [Input::Packet(_)]));
        f.push(b'a');
        assert_eq!(feed(&close(&f)), [Input::Damaged]);
    }

    #[test]
    fn encoding_round_trips() {
        let all: Vec<u8> = (0..=255).collect();
        let mut out = vec![];
        encode(&all, &mut out);
        assert_eq!(feed(&out), [packet(&all)]);
        assert_eq!(from_hex(to_hex(&all).as_bytes()), Some(all));
        assert_eq!(from_hex(b"123"), None);
        assert_eq!(number(b"FFFFffff"), Some(u32::MAX));
        assert_eq!(number(b"0000000100000000"), None);
        assert_eq!((number(b""), number(b"-1")), (None, None));
    }
}
