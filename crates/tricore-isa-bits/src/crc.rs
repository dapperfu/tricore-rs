//! Cyclic redundancy checks.

/// CRC-32 of IEEE 802.3 over `bytes`, in order. The seed and the result carry the final
/// inversion, so a seed of zero starts a standard checksum and a result continues it.
pub fn crc32(seed: u32, bytes: &[u8]) -> u32 {
    const POLYNOMIAL: u32 = 0x04C1_1DB7_u32.reverse_bits();
    !bytes.iter().fold(!seed, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |crc, _| {
            crc >> 1 ^ if crc & 1 != 0 { POLYNOMIAL } else { 0 }
        })
    })
}

/// Checksum of 1 to 8 data bits with a polynomial of 1 to 16 bits.
///
/// `control` holds the data width less one in bits 2:0, least significant data bit first in
/// bit 8, inversion of seed and result in bit 9, the checksum width less one in bits 15:12 and
/// the polynomial in bits 31:16.
pub fn crcn(seed: u32, control: u32, data: u32) -> u32 {
    let data_width = (control & 7) + 1;
    let width = (control >> 12 & 15) + 1;
    let mask = (1u32 << width) - 1;
    let polynomial = control >> 16 & mask;
    let invert = if control & 1 << 9 != 0 { mask } else { 0 };
    let lsb_first = control & 1 << 8 != 0;

    let crc = (0..data_width).fold((seed ^ invert) & mask, |crc, i| {
        let position = if lsb_first { i } else { data_width - 1 - i };
        let feedback = (crc >> (width - 1) ^ data >> position) & 1;
        (crc << 1 ^ if feedback != 0 { polynomial } else { 0 }) & mask
    });
    crc ^ invert
}
