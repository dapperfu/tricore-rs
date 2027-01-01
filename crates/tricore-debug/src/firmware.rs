use crate::elf::{self, Isa, Section, Segment};
use crate::image::{Image, LoadError, MAX_FILE, err};
use crate::lines::Lines;
use crate::records::{intel_hex, s_record};
use crate::symbols::Symbols;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Elf,
    IntelHex,
    SRecord,
}

/// A validated firmware file: what to load, and what is known about it.
///
/// The two record formats carry only the image. Everything else is empty for them.
#[derive(Clone, Debug, Default)]
pub struct Firmware {
    pub format: Format,
    pub image: Image,
    /// `e_flags` of an ELF file.
    pub flags: u32,
    pub segments: Vec<Segment>,
    pub sections: Vec<Section>,
    pub symbols: Symbols,
    /// Remarks that do not prevent loading.
    pub notes: Vec<String>,
    debug: Vec<(String, Vec<u8>)>,
}

impl Firmware {
    /// Recognizes the format by the first bytes. A damaged or hostile file gives an error.
    pub fn parse(file: &[u8]) -> Result<Self, LoadError> {
        if file.len() > MAX_FILE {
            return err(format!(
                "the file has {} bytes, the limit is {MAX_FILE}",
                file.len()
            ));
        }
        let records = |format, image| Firmware {
            format,
            image,
            ..Firmware::default()
        };
        if file.starts_with(b"\x7FELF") {
            let elf = elf::parse(file)?;
            return Ok(Firmware {
                format: Format::Elf,
                image: elf.image,
                flags: elf.flags,
                segments: elf.segments,
                sections: elf.sections,
                symbols: elf.symbols,
                notes: elf.notes,
                debug: elf.debug,
            });
        }
        match file.trim_ascii_start() {
            [b':', ..] => Ok(records(Format::IntelHex, intel_hex(file)?)),
            [b'S', b'0'..=b'9', ..] => Ok(records(Format::SRecord, s_record(file)?)),
            _ => err("neither an ELF file, nor Intel HEX or S-records"),
        }
    }

    /// The instruction set version the program was built for, when the file tells it.
    pub fn isa(&self) -> Option<Isa> {
        Isa::from_flags(self.flags)
    }

    /// Source lines from the DWARF sections. Empty when the file has none.
    pub fn lines(&self) -> Result<Lines, LoadError> {
        Lines::parse(|name| {
            self.debug
                .iter()
                .find(|(n, _)| n == name)
                .map_or(&[][..], |(_, data)| data)
        })
    }
}
