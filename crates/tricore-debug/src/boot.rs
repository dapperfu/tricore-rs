use std::fmt;

/// The header identifies itself with this number.
const ID: u16 = 0xB359;

/// A boot mode header, as the boot firmware finds it in a UCB.
///
/// Purpose: Tell where the boot firmware starts the user code.
/// Rationale: `mode` is the plain register-like value. Its bits are described only in the family
/// manual, which is not available locally, so they are not interpreted here.
/// Requirements: None
/// Plans: 55@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD BaseSw/Infra/Ssw/TC3xx/Tricore/Ifx_Ssw.h, Ifx_Ssw_Bmhd
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BootHeader {
    /// Boot mode index (BMI).
    pub mode: u16,
    /// Start address of the user code (STAD).
    pub start: u32,
    /// The confirmation code of the UCB. iLLD writes [`BootHeader::CONFIRMATION`].
    pub confirmation: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootHeaderError {
    /// Fewer bytes than [`BootHeader::SIZE`].
    Short(usize),
    /// Not a boot mode header. Erased flash has zeros here.
    Id(u16),
    Crc {
        stored: u32,
        computed: u32,
    },
    InvertedCrc {
        stored: u32,
        computed: u32,
    },
}

impl fmt::Display for BootHeaderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Short(len) => write!(
                f,
                "a boot mode header needs {} bytes, not {len}",
                BootHeader::SIZE
            ),
            Self::Id(id) => write!(f, "the boot mode header ID is 0x{id:04X}, not 0x{ID:04X}"),
            Self::Crc { stored, computed } => write!(
                f,
                "the boot mode header has CRC 0x{stored:08X}, its content has 0x{computed:08X}"
            ),
            Self::InvertedCrc { stored, computed } => write!(
                f,
                "the boot mode header has inverted CRC 0x{stored:08X}, its content has \
                 0x{computed:08X}"
            ),
        }
    }
}
impl std::error::Error for BootHeaderError {}

impl BootHeader {
    /// Bytes up to and including the confirmation code.
    pub const SIZE: usize = 0x1F4;
    pub const CONFIRMATION: u32 = 0x4321_1234;

    pub fn parse(bytes: &[u8]) -> Result<Self, BootHeaderError> {
        let word = |at: usize| {
            let b = bytes.get(at..)?.first_chunk()?;
            Some(u32::from_le_bytes(*b))
        };
        let fields = (word(0), word(4), word(8), word(12), word(0x1F0));
        let (Some(head), Some(start), Some(crc), Some(inverted), Some(confirmation)) = fields
        else {
            return Err(BootHeaderError::Short(bytes.len()));
        };
        let id = (head >> 16) as u16;
        if id != ID {
            return Err(BootHeaderError::Id(id));
        }
        let computed = crc32(&[head, start]);
        if crc != computed {
            return Err(BootHeaderError::Crc {
                stored: crc,
                computed,
            });
        }
        if inverted != !computed {
            return Err(BootHeaderError::InvertedCrc {
                stored: inverted,
                computed: !computed,
            });
        }
        Ok(BootHeader {
            mode: head as u16,
            start,
            confirmation,
        })
    }
}

/// CRC-32 of IEEE 802.3 over words, the most significant byte of each word first.
fn crc32(words: &[u32]) -> u32 {
    let bytes = words.iter().flat_map(|w| w.to_be_bytes());
    !bytes.fold(!0, |crc, b| {
        (0..8).fold(crc ^ u32::from(b), |c, _| {
            c >> 1 ^ (c & 1).wrapping_neg() & 0xEDB8_8320
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(words: [u32; 4]) -> Vec<u8> {
        let mut b: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        b.resize(0x1F0, 0);
        b.extend(0x4321_1234u32.to_le_bytes());
        b
    }

    #[test]
    fn crc_examples_of_illd() {
        // Ifx_Ssw.h, and the TC37A example Ifx_Cfg_SswBmhd.c.
        assert_eq!(crc32(&[0xB359_00FE, 0xA00A_0000]), 0x3CEE_D0A6);
        assert_eq!(
            BootHeader::parse(&header([
                0xB359_007F,
                0xA000_0000,
                0xBDFF_CC52,
                0x4200_33AD
            ])),
            Ok(BootHeader {
                mode: 0x7F,
                start: 0xA000_0000,
                confirmation: BootHeader::CONFIRMATION,
            })
        );
    }

    #[test]
    fn damaged_headers_are_refused() {
        let good = [0xB359_007F, 0xA000_0000, 0xBDFF_CC52, 0x4200_33AD];
        let parse = |w| BootHeader::parse(&header(w)).unwrap_err();
        assert_eq!(parse([0; 4]), BootHeaderError::Id(0));
        let [a, b, c, d] = good;
        assert!(matches!(
            parse([a, b + 2, c, d]),
            BootHeaderError::Crc { .. }
        ));
        assert!(matches!(
            parse([a, b, c, d ^ 1]),
            BootHeaderError::InvertedCrc { .. }
        ));
        let short = &header(good)[..0x1F3];
        assert_eq!(BootHeader::parse(short), Err(BootHeaderError::Short(0x1F3)));
    }
}
