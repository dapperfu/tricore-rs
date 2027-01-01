//! Frame encoding against bit strings computed outside this crate, and decoding.

use periph_can::{CanFormat, CanFrame, Decoder, FdFormat, MAX_DATA, Step, crc15};
use proptest::prelude::*;

const ISO: FdFormat = FdFormat {
    iso: true,
    exception: true,
};

fn fd(iso: bool, brs: bool, esi: bool) -> CanFormat {
    CanFormat::Fd { iso, brs, esi }
}

fn frame(id: u32, extended: bool, format: CanFormat, data: &[u8]) -> CanFrame {
    CanFrame::new(id, extended, format, data).expect("valid frame")
}

/// The bits as a hexadecimal number behind a leading one.
fn hex(bits: &[bool]) -> String {
    let mut digits: Vec<bool> = vec![true];
    digits.extend(bits);
    while !digits.len().is_multiple_of(4) {
        digits.insert(0, false);
    }
    digits
        .chunks(4)
        .map(|c| format!("{:X}", c.iter().fold(0, |n, &b| n << 1 | u8::from(b))))
        .collect()
}

fn decode(bits: &[bool], fd: Option<FdFormat>) -> Option<(CanFrame, bool)> {
    let mut decoder = Decoder::new(fd);
    for (i, &bit) in bits.iter().enumerate() {
        if let Step::Done { crc_ok } = decoder.push(bit).ok()? {
            return (i + 1 == bits.len()).then(|| (decoder.frame(), crc_ok));
        }
    }
    None
}

/// The expected strings come from a separate script that divides integers. It shares no code
/// with the encoder.
#[test]
fn encoding_matches_an_independent_computation() {
    let counting: Vec<u8> = (0..20).collect();
    let classic = CanFormat::Classic;
    let remote = CanFrame {
        remote: true,
        ..Default::default()
    };
    let cases = [
        (
            frame(
                0x777,
                false,
                classic,
                &[0x1A, 0xC0, 0xCA, 0xC0, 0x11, 0xBA, 0x5E, 0xBA],
            ),
            "5DDC416B05958211BA5EBA0890",
        ),
        (
            frame(0x123_4567, true, classic, &[0, 0xFF]),
            "10647A2B383043EF93E8",
        ),
        (remote, "20824173C5"),
        (frame(0, false, classic, &[0]), "410411044426"),
        (
            frame(0x444, false, fd(true, true, false), &[0xF8, 0x0F, 0xFF]),
            "288851F609F7DB2EEFBC",
        ),
        (
            frame(0x444, false, fd(false, true, false), &[0xF8, 0x0F, 0xFF]),
            "144428FB04FBED9346A",
        ),
        (
            frame(0xAAB_BCCD, true, fd(true, false, true), &counting),
            "2555F3CCD4D820830504C18250705C2092141B0C168707C2091121306394C92",
        ),
        (
            frame(0, false, fd(true, false, false), &[]),
            "104108254692BD",
        ),
    ];
    for (frame, expected) in cases {
        assert_eq!(hex(&frame.encode().bits), expected, "{frame:?}");
    }
}

/// CRC catalogue: CRC-15/CAN has check value 0x059E over the ASCII digits 1 to 9.
#[test]
fn crc15_has_the_published_check_value() {
    let bits: Vec<bool> = b"123456789"
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |i| byte >> i & 1 != 0))
        .collect();
    assert_eq!(crc15(&bits), 0x059E);
}

#[test]
fn only_lengths_with_a_code_make_a_frame() {
    assert!(CanFrame::new(1, false, CanFormat::Classic, &[0; 9]).is_none());
    assert!(CanFrame::new(1, false, fd(true, false, false), &[0; 9]).is_none());
    assert!(CanFrame::new(0x800, false, CanFormat::Classic, &[]).is_none());
    let longest = frame(1, false, fd(true, false, false), &[0; 64]);
    assert_eq!(longest.dlc, 15);
}

#[test]
fn a_classic_node_rejects_the_fdf_bit() {
    let bits = frame(1, false, fd(true, false, false), &[1]).encode().bits;
    assert_eq!(decode(&bits, None), None);
}

#[test]
fn a_recessive_res_bit_is_a_protocol_exception() {
    let wire = frame(0x555, false, fd(true, true, false), &[1]).encode();
    let res = wire.brs.expect("FD frame") - 1;
    let mut decoder = Decoder::new(Some(ISO));
    for &bit in &wire.bits[..res] {
        assert_eq!(decoder.push(bit), Ok(Step::More));
    }
    assert!(decoder.expects_res());
    assert_eq!(decoder.push(true), Ok(Step::Exception));
}

fn any_frame() -> impl Strategy<Value = CanFrame> {
    (
        any::<u32>(),
        any::<bool>(),
        any::<[bool; 4]>(),
        0u8..16,
        proptest::collection::vec(any::<u8>(), MAX_DATA),
    )
        .prop_map(|(id, extended, [is_fd, brs, esi, remote], dlc, bytes)| {
            let mut frame = CanFrame {
                id: id & if extended { 0x1FFF_FFFF } else { 0x7FF },
                extended,
                remote: remote && !is_fd,
                format: if is_fd {
                    fd(true, brs, esi)
                } else {
                    CanFormat::Classic
                },
                dlc,
                ..Default::default()
            };
            let len = frame.data_len();
            frame.data[..len].copy_from_slice(&bytes[..len]);
            frame
        })
}

proptest! {
    #[test]
    fn decoding_gives_the_frame_back(frame in any_frame()) {
        prop_assert_eq!(decode(&frame.encode().bits, Some(ISO)), Some((frame, true)));
    }

    /// Both CRCs find every single bit error, whether it shows as a stuff, form or CRC error or
    /// as a frame of another length.
    #[test]
    fn a_flipped_bit_never_gives_a_valid_frame(frame in any_frame(), at in any::<prop::sample::Index>()) {
        let mut bits = frame.encode().bits;
        let i = at.index(bits.len());
        bits[i] = !bits[i];
        let accepted = matches!(decode(&bits, Some(ISO)), Some((_, true)));
        prop_assert!(!accepted);
    }
}
