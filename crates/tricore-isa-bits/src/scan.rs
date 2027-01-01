//! Counting and bit permutation.

/// Copies of the sign bit below the sign bit itself.
pub fn leading_signs(value: u32) -> u32 {
    (value ^ (value as i32 >> 31) as u32).leading_zeros() - 1
}

pub fn leading_signs_half(value: u16) -> u16 {
    (leading_signs(value as i16 as u32) - 16) as u16
}

/// Parity of every byte, in bit 0 of that byte.
pub fn parity(value: u32) -> u32 {
    u32::from_le_bytes(value.to_le_bytes().map(|b| (b.count_ones() & 1) as u8))
}

/// Spreads the low 16 bits over the even bit positions.
fn spread(value: u32) -> u32 {
    let mut v = value & 0xFFFF;
    v = (v | v << 8) & 0x00FF_00FF;
    v = (v | v << 4) & 0x0F0F_0F0F;
    v = (v | v << 2) & 0x3333_3333;
    (v | v << 1) & 0x5555_5555
}

/// Collects the even bit positions in the low 16 bits.
fn gather(value: u32) -> u32 {
    let mut v = value & 0x5555_5555;
    v = (v | v >> 1) & 0x3333_3333;
    v = (v | v >> 2) & 0x0F0F_0F0F;
    v = (v | v >> 4) & 0x00FF_00FF;
    (v | v >> 8) & 0xFFFF
}

/// Interleaves two halfwords, with `odd` at the odd positions.
pub fn merge(odd: u32, even: u32) -> u32 {
    spread(odd) << 1 | spread(even)
}

/// Inverse of `merge`: odd bits in the high word, even bits in the low word.
pub fn split(value: u32) -> u64 {
    u64::from(gather(value >> 1)) << 32 | u64::from(gather(value))
}
