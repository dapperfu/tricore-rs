//! The checksum of the DMA: CRC-32 of IEEE 802.3.
//!
//! Reference: AURIX code example iLLD_TC3XX_ADS_DMA_CRC32 (README and DMA_Mem_CRC.c) chains the
//! CPU instruction CRC32 over the moved words and expects RDCRCR.

const POLYNOMIAL: u32 = 0xEDB8_8320;

/// Continues `crc` over `bytes`. Zero starts a new checksum.
pub fn crc32(crc: u32, bytes: impl IntoIterator<Item = u8>) -> u32 {
    !bytes.into_iter().fold(!crc, |crc, byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| {
            c >> 1 ^ (c & 1).wrapping_neg() & POLYNOMIAL
        })
    })
}

#[cfg(test)]
mod tests {
    use super::crc32;

    /// The check value of CRC-32 in the catalogue of parametrised CRC algorithms.
    #[test]
    fn check_value() {
        assert_eq!(crc32(0, *b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(crc32(0, *b"12345"), *b"6789"), 0xCBF4_3926);
    }
}
