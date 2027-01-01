//! Reader for 32-bit little-endian TriCore ELF files, relocatable and executable.

use crate::error::LinkError;

pub const EM_TRICORE: u16 = 44;
pub const ET_REL: u16 = 1;
pub const ET_EXEC: u16 = 2;
pub const SHT_PROGBITS: u32 = 1;
pub const SHT_SYMTAB: u32 = 2;
pub const SHT_STRTAB: u32 = 3;
pub const SHT_RELA: u32 = 4;
pub const SHT_NOBITS: u32 = 8;
pub const SHF_WRITE: u32 = 1;
pub const SHF_ALLOC: u32 = 2;
pub const SHF_EXEC: u32 = 4;
pub const SHN_UNDEF: u16 = 0;
pub const SHN_ABS: u16 = 0xFFF1;
pub const PT_LOAD: u32 = 1;

pub(crate) const IDENT: [u8; 7] = [0x7F, b'E', b'L', b'F', 1, 1, 1];
pub(crate) const EHDR: usize = 52;
pub(crate) const PHDR: usize = 32;
pub(crate) const SHDR: usize = 40;
pub(crate) const SYM: usize = 16;
pub(crate) const RELA: usize = 12;

#[derive(Clone, Debug)]
pub struct Section<'a> {
    pub name: &'a str,
    pub kind: u32,
    pub flags: u32,
    pub addr: u32,
    /// Size in memory. `data` is empty for SHT_NOBITS.
    pub size: u32,
    pub link: u32,
    pub info: u32,
    pub align: u32,
    pub data: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Symbol<'a> {
    pub name: &'a str,
    pub value: u32,
    pub size: u32,
    pub info: u8,
    pub other: u8,
    pub section: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment<'a> {
    pub kind: u32,
    pub vaddr: u32,
    pub paddr: u32,
    pub memsz: u32,
    pub flags: u32,
    pub data: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rela {
    pub offset: u32,
    pub kind: u8,
    pub symbol: u32,
    pub addend: u32,
}

#[derive(Clone, Debug)]
pub struct Elf<'a> {
    pub kind: u16,
    pub flags: u32,
    pub entry: u32,
    pub sections: Vec<Section<'a>>,
    pub segments: Vec<Segment<'a>>,
    pub symbols: Vec<Symbol<'a>>,
}

fn array<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at.checked_add(N)?)?.try_into().ok()
}
fn half(data: &[u8], at: usize) -> Option<u16> {
    array(data, at).map(u16::from_le_bytes)
}
pub(crate) fn word(data: &[u8], at: usize) -> Option<u32> {
    array(data, at).map(u32::from_le_bytes)
}
fn slice(data: &[u8], at: u32, len: u32) -> Option<&[u8]> {
    data.get(at as usize..(at as usize).checked_add(len as usize)?)
}
fn string(table: &[u8], at: u32) -> Option<&str> {
    let tail = table.get(at as usize..)?;
    let end = tail.iter().position(|&b| b == 0)?;
    std::str::from_utf8(&tail[..end]).ok()
}

/// A table of `count` records of `size` bytes at file offset `at`.
fn records(
    data: &[u8],
    at: u32,
    count: u16,
    size: usize,
) -> Option<std::slice::ChunksExact<'_, u8>> {
    let len = u32::from(count) * size as u32;
    Some(slice(data, at, len)?.chunks_exact(size))
}

impl<'a> Elf<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Self, LinkError> {
        let header = file
            .get(..EHDR)
            .ok_or(LinkError::Malformed("shorter than its header"))?;
        if !header.starts_with(&IDENT) {
            return Err(LinkError::Malformed("not a 32-bit little-endian ELF file"));
        }
        if half(header, 18) != Some(EM_TRICORE) {
            return Err(LinkError::Malformed("not for TriCore"));
        }
        if half(header, 46) != Some(SHDR as u16) {
            return Err(LinkError::Malformed("section header size"));
        }
        let sections = sections(file, header).ok_or(LinkError::Malformed("section table"))?;
        let symbols = symbols(&sections).ok_or(LinkError::Malformed("symbol table"))?;
        let segments = segments(file, header).ok_or(LinkError::Malformed("program headers"))?;
        let field = |at| word(header, at).ok_or(LinkError::Malformed("header"));
        Ok(Elf {
            kind: half(header, 16).ok_or(LinkError::Malformed("header"))?,
            flags: field(36)?,
            entry: field(24)?,
            sections,
            segments,
            symbols,
        })
    }

    /// Value of a defined symbol.
    pub fn symbol(&self, name: &str) -> Option<u32> {
        self.symbols
            .iter()
            .find(|s| s.name == name && s.section != SHN_UNDEF)
            .map(|s| s.value)
    }

    /// Contents of the loaded image at a virtual address.
    pub fn bytes(&self, vaddr: u32, len: u32) -> Option<&'a [u8]> {
        self.segments
            .iter()
            .find_map(|s| slice(s.data, vaddr.checked_sub(s.vaddr)?, len))
    }
}

fn sections<'a>(file: &'a [u8], header: &[u8]) -> Option<Vec<Section<'a>>> {
    let raw = || records(file, word(header, 32)?, half(header, 48)?, SHDR);
    let contents = |h: &[u8]| {
        if word(h, 4)? == SHT_NOBITS {
            return Some(&file[..0]);
        }
        slice(file, word(h, 16)?, word(h, 20)?)
    };
    let names = contents(raw()?.nth(half(header, 50)? as usize)?)?;
    raw()?
        .map(|h| {
            Some(Section {
                name: string(names, word(h, 0)?)?,
                kind: word(h, 4)?,
                flags: word(h, 8)?,
                addr: word(h, 12)?,
                size: word(h, 20)?,
                link: word(h, 24)?,
                info: word(h, 28)?,
                align: word(h, 32)?,
                data: contents(h)?,
            })
        })
        .collect()
}

fn symbols<'a>(sections: &[Section<'a>]) -> Option<Vec<Symbol<'a>>> {
    let Some(table) = sections.iter().find(|s| s.kind == SHT_SYMTAB) else {
        return Some(Vec::new());
    };
    let names = sections.get(table.link as usize)?.data;
    table
        .data
        .as_chunks::<SYM>()
        .0
        .iter()
        .map(|s| {
            Some(Symbol {
                name: string(names, word(s, 0)?)?,
                value: word(s, 4)?,
                size: word(s, 8)?,
                info: s[12],
                other: s[13],
                section: half(s, 14)?,
            })
        })
        .collect()
}

fn segments<'a>(file: &'a [u8], header: &[u8]) -> Option<Vec<Segment<'a>>> {
    let count = half(header, 44)?;
    if count == 0 {
        return Some(Vec::new());
    }
    if half(header, 42)? != PHDR as u16 {
        return None;
    }
    records(file, word(header, 28)?, count, PHDR)?
        .map(|p| {
            Some(Segment {
                kind: word(p, 0)?,
                vaddr: word(p, 8)?,
                paddr: word(p, 12)?,
                memsz: word(p, 20)?,
                flags: word(p, 24)?,
                data: slice(file, word(p, 4)?, word(p, 16)?)?,
            })
        })
        .collect()
}

pub(crate) fn relocations(section: &Section<'_>) -> impl Iterator<Item = Rela> {
    section.data.as_chunks::<RELA>().0.iter().filter_map(|r| {
        let info = word(r, 4)?;
        Some(Rela {
            offset: word(r, 0)?,
            kind: info as u8,
            symbol: info >> 8,
            addend: word(r, 8)?,
        })
    })
}
