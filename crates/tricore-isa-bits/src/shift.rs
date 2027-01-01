//! Shifts and byte shuffle. A positive count shifts left, a negative one shifts right.
use tricore_base::sext;

/// Result of an arithmetic shift before it is cut to 32 bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arithmetic {
    pub exact: i64,
    /// Any one bit was shifted out.
    pub carry: bool,
}

impl Arithmetic {
    pub fn overflow(self) -> bool {
        i32::try_from(self.exact).is_err()
    }
    /// Bits 31 and 30 of the result differ.
    pub fn advanced_overflow(self) -> bool {
        let r = self.exact as u32;
        (r ^ r << 1) >> 31 != 0
    }
    pub fn saturated(self) -> u32 {
        self.exact.clamp(i32::MIN.into(), i32::MAX.into()) as u32
    }
}

/// Only the low 6 bits of `count` are used: -32 to 31.
pub fn logical(value: u32, count: u32) -> u32 {
    let count = sext(count, 6);
    let value = u64::from(value);
    if count >= 0 {
        (value << count) as u32
    } else {
        (value >> -count) as u32
    }
}

pub fn arithmetic(value: u32, count: u32) -> Arithmetic {
    let count = sext(count, 6);
    let wide = i64::from(value as i32);
    if count >= 0 {
        Arithmetic {
            exact: wide << count,
            carry: u64::from(value) << count >> 32 != 0,
        }
    } else {
        Arithmetic {
            exact: wide >> -count,
            carry: u64::from(value) << (64 + count) != 0,
        }
    }
}

/// Applies `f` to both halfwords.
pub fn halves(value: u32, f: impl Fn(u16) -> u16) -> u32 {
    u32::from(f((value >> 16) as u16)) << 16 | u32::from(f(value as u16))
}

/// Only the low 5 bits of `count` are used: -16 to 15.
pub fn logical_halves(value: u32, count: u32) -> u32 {
    let count = sext(count, 5) as u32;
    halves(value, |h| logical(h.into(), count) as u16)
}

pub fn arithmetic_halves(value: u32, count: u32) -> u32 {
    let count = sext(count, 5) as u32;
    halves(value, |h| arithmetic(h as i16 as u32, count).exact as u16)
}

/// Builds each result byte from the source byte that two bits of `control` select. Bit 8
/// reverses the bits in every byte.
pub fn shuffle(value: u32, control: u32) -> u32 {
    let source = value.to_le_bytes();
    let mut result = [0; 4];
    for (i, byte) in result.iter_mut().enumerate() {
        *byte = source[(control >> (2 * i) & 3) as usize];
        if control & 0x100 != 0 {
            *byte = byte.reverse_bits();
        }
    }
    u32::from_le_bytes(result)
}
