//! Conversion between single precision numbers and separate exponent and mantissa.

const INFINITY: u32 = 0xFF << 23;

/// Exponent without bias in the high word, mantissa as 2.30 fraction in the low word.
pub fn unpack(value: u32) -> u64 {
    let biased = value >> 23 & 0xFF;
    let fraction = (value & 0x7F_FFFF) << 7;
    let (exponent, mantissa) = match biased {
        0xFF => (255, fraction),
        0 if fraction == 0 => (-127, 0),
        0 => (-126, fraction),
        _ => (biased as i32 - 127, fraction | 1 << 30),
    };
    u64::from(exponent as u32) << 32 | u64::from(mantissa)
}

/// Inverse of `unpack` after normalization, which puts the leading one in bit 31 and so
/// lowers the exponent by one. Rounds to nearest even; `sticky` stands for lower bits that the
/// normalization lost.
pub fn pack(value: u64, sign: u32, sticky: bool) -> u32 {
    let exponent = (value >> 32) as i32;
    let mantissa = value as u32;
    let normal = mantissa >> 31 != 0;
    let fraction = mantissa >> 8 & 0x7F_FFFF;
    let round = mantissa & 0x80 != 0 && (mantissa & 0x100 != 0 || mantissa & 0x7F != 0 || sticky);
    let magnitude = match (normal, exponent) {
        (false, 255) => INFINITY | fraction,
        (true, 127..) => INFINITY,
        (true, ..=-128) => 0,
        // A carry out of the fraction moves into the exponent, which is the correct result.
        (true, _) => (((exponent + 128) as u32) << 23 | fraction) + u32::from(round),
        (false, _) if mantissa == 0 => 0,
        (false, _) => fraction + u32::from(round),
    };
    sign & 1 << 31 | magnitude
}
