//! Bit fields. `None` is a field for which the architecture leaves the result undefined.

fn mask(pos: u32, width: u32) -> Option<u32> {
    (pos + width <= 32).then(|| (((1u64 << width) - 1) << pos) as u32)
}

pub fn extract_unsigned(value: u32, pos: u32, width: u32) -> Option<u32> {
    Some((value & mask(pos, width)?) >> pos)
}

/// A field of width zero has no sign bit. The manual (page 3-106) leaves it undefined for
/// EXTR.U as well, where zero is the natural result.
pub fn extract_signed(value: u32, pos: u32, width: u32) -> Option<u32> {
    if width == 0 || pos + width > 32 {
        return None;
    }
    Some(((value << (32 - pos - width)) as i32 >> (32 - width)) as u32)
}

pub fn insert(target: u32, value: u32, pos: u32, width: u32) -> Option<u32> {
    let mask = mask(pos, width)?;
    Some(target & !mask | value << pos & mask)
}

/// Mask in the high word and shifted value in the low word, as LDMST takes them.
pub fn imask(value: u32, pos: u32, width: u32) -> Option<u64> {
    Some(u64::from(mask(pos, width)?) << 32 | u64::from(value << pos))
}

/// Word that starts `pos` bits below the top of `high:low`.
pub fn extract_double(high: u32, low: u32, pos: u32) -> u32 {
    ((u64::from(high) << 32 | u64::from(low)) << (pos & 31) >> 32) as u32
}
