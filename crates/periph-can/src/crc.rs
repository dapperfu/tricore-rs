//! CRC polynomials of classic CAN and CAN FD.

/// Remainder of a bitwise CRC. The polynomial includes its highest term.
fn remainder(
    bits: impl IntoIterator<Item = bool>,
    width: u32,
    polynomial: u32,
    initial: u32,
) -> u32 {
    let top = 1 << width;
    bits.into_iter().fold(initial, |crc, bit| {
        let next = (crc << 1) ^ if bit { top } else { 0 };
        if next & top != 0 {
            next ^ polynomial
        } else {
            next
        }
    })
}

/// CRC-15 of classic CAN: x15+x14+x10+x8+x7+x4+x3+1, initial value 0.
pub fn crc15(bits: &[bool]) -> u16 {
    remainder(bits.iter().copied(), 15, 0xC599, 0) as u16
}

/// CRC of a CAN FD frame with a CRC field of 17 or 21 bits.
///
/// Purpose: The ISO format starts with the highest bit set, the original Bosch format at zero.
/// Assumptions: ISO 11898-1:2015 is not available locally. The initial values come from knowledge
/// of the standard; the polynomials are those of the MPC5748G manual cited by e200-rs.
pub fn crc_fd(bits: impl IntoIterator<Item = bool>, width: u32, iso: bool) -> u32 {
    let polynomial = if width == 17 { 0x3685B } else { 0x30_2899 };
    let initial = if iso { 1 << (width - 1) } else { 0 };
    remainder(bits, width, polynomial, initial)
}
