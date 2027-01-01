use std::fmt;

/// Why an object cannot be linked. Every variant names what to correct in the source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkError {
    /// The input is not a well-formed TriCore ELF file.
    Malformed(&'static str),
    /// No layout rule places this section.
    NoRule(String),
    /// The sections do not fit in the region.
    RegionFull {
        region: &'static str,
        section: String,
    },
    Undefined(String),
    Duplicate(String),
    UnsupportedRelocation {
        section: String,
        offset: u32,
        kind: u8,
    },
    /// The value does not fit in the field of the relocation.
    OutOfRange {
        section: String,
        offset: u32,
        symbol: String,
        value: u32,
    },
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Malformed(what) => write!(f, "malformed ELF file: {what}"),
            LinkError::NoRule(section) => {
                write!(f, "the layout has no place for section {section}")
            }
            LinkError::RegionFull { region, section } => {
                write!(f, "section {section} does not fit in region {region}")
            }
            LinkError::Undefined(symbol) => write!(f, "undefined symbol {symbol}"),
            LinkError::Duplicate(symbol) => {
                write!(
                    f,
                    "symbol {symbol} is reserved for the linker but defined in the object"
                )
            }
            LinkError::UnsupportedRelocation {
                section,
                offset,
                kind,
            } => write!(
                f,
                "{section}+0x{offset:x}: relocation type {kind} is not supported"
            ),
            LinkError::OutOfRange {
                section,
                offset,
                symbol,
                value,
            } => write!(
                f,
                "{section}+0x{offset:x}: value 0x{value:08x} of {symbol} does not fit in the field"
            ),
        }
    }
}
impl std::error::Error for LinkError {}
