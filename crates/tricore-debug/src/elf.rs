use crate::image::{Block, Image, Load, MAX_MEMORY, err};
use crate::symbols::{Symbol, SymbolKind, Symbols};
use std::fmt;

const EM_TRICORE: u16 = 44;
const PT_LOAD: u32 = 1;
const SHF_ALLOC: u32 = 2;
const SHF_EXECINSTR: u32 = 4;
/// Standard ELF meaning. The TriCore EABI gives the same bit to SHF_TRICORE_NOREAD, which makes
/// no sense for a debug section.
const SHF_COMPRESSED: u32 = 0x800;
const SHT_SYMTAB: u32 = 2;
const SHT_STRTAB: u32 = 3;
const SHT_NOBITS: u32 = 8;

/// Instruction set versions, oldest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Isa {
    V1_1,
    V1_2,
    V1_3,
    V1_3_1,
    V1_6,
    V1_6_1,
    V1_6_2,
    V1_8,
}

/// `e_flags` bits, newest version first.
///
/// Reference: tricore-eabi-v2-3.pdf, table 7, for V1.1 to V1.3. The later ones are not in any
/// local document; they are what the GNU assembler writes for its `-mtc131` to `-mtc18` options.
const ISA_FLAGS: [(u32, Isa, &str); 8] = [
    (0x0008_0000, Isa::V1_8, "TC1.8"),
    (0x0010_0000, Isa::V1_6_2, "TC1.6.2"),
    (0x0020_0000, Isa::V1_6_1, "TC1.6.1"),
    (0x0040_0000, Isa::V1_6, "TC1.6"),
    (0x0080_0000, Isa::V1_3_1, "TC1.3.1"),
    (0x2000_0000, Isa::V1_3, "TC1.3"),
    (0x4000_0000, Isa::V1_2, "TC1.2"),
    (0x8000_0000, Isa::V1_1, "TC1.1"),
];

impl Isa {
    /// The newest version that `e_flags` names. Other toolchains may leave the flags empty.
    pub fn from_flags(flags: u32) -> Option<Self> {
        ISA_FLAGS
            .iter()
            .find(|(bit, _, _)| flags & bit != 0)
            .map(|(_, isa, _)| *isa)
    }
}

impl fmt::Display for Isa {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = ISA_FLAGS.iter().find(|(_, isa, _)| isa == self);
        f.write_str(name.map_or("", |(_, _, name)| name))
    }
}

/// A part of memory that the file describes, from a PT_LOAD program header or, without those,
/// from an allocated section.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    pub offset: u32,
    /// Where the program uses it (VMA).
    pub virtual_address: u32,
    /// Where its bytes are programmed (LMA).
    pub physical_address: u32,
    /// Bytes from the file. The rest up to `memory_size` is for the startup code to clear and is
    /// not part of the image, because a flash tool does not write it either.
    pub file_size: u32,
    pub memory_size: u32,
    /// Flags of the program header: 1 execute, 2 write, 4 read.
    pub flags: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub kind: u32,
    pub flags: u32,
    pub address: u32,
    pub offset: u32,
    pub size: u32,
    link: u32,
    entry_size: u32,
}

impl Section {
    pub fn is_allocated(&self) -> bool {
        self.flags & SHF_ALLOC != 0
    }
    pub fn is_code(&self) -> bool {
        self.flags & SHF_EXECINSTR != 0
    }
    pub fn contains(&self, address: u32) -> bool {
        self.is_allocated() && address.wrapping_sub(self.address) < self.size
    }
    fn has_content(&self) -> bool {
        self.kind != 0 && self.kind != SHT_NOBITS && self.size > 0
    }
}

/// What an ELF file holds.
pub(crate) struct Elf {
    pub image: Image,
    pub flags: u32,
    pub segments: Vec<Segment>,
    pub sections: Vec<Section>,
    pub symbols: Symbols,
    pub debug: Vec<(String, Vec<u8>)>,
    pub notes: Vec<String>,
}

#[derive(Clone, Copy)]
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(self, offset: u64, len: u64, what: &str) -> Load<&'a [u8]> {
        let range = usize::try_from(offset)
            .ok()
            .zip(usize::try_from(offset.saturating_add(len)).ok());
        match range.and_then(|(from, to)| self.0.get(from..to)) {
            Some(b) => Ok(b),
            None => err(format!(
                "{what} (offset 0x{offset:X}, {len} bytes) is outside the file of {} bytes",
                self.0.len()
            )),
        }
    }
    /// The records of a table whose entries are `size` bytes long.
    fn table(
        self,
        offset: u32,
        count: u32,
        size: u32,
        what: &str,
    ) -> Load<impl Iterator<Item = Record<'a>> + Clone + use<'a>> {
        let all = self.bytes(offset.into(), u64::from(count) * u64::from(size), what)?;
        Ok(all.chunks_exact(size.max(1) as usize).map(Record))
    }
}

/// A fixed-size record. Offsets beyond its end read as zero, which the callers never use.
#[derive(Clone, Copy)]
struct Record<'a>(&'a [u8]);

impl Record<'_> {
    fn half(self, at: usize) -> u16 {
        let b = |i| self.0.get(at + i).copied().unwrap_or(0);
        u16::from_le_bytes([b(0), b(1)])
    }
    fn word(self, at: usize) -> u32 {
        u32::from(self.half(at)) | u32::from(self.half(at + 2)) << 16
    }
}

/// Reads NUL-terminated names, with a limit on their total size.
///
/// Rationale: Many entries can name the same long string, so the sum is not bounded by the file.
struct Names {
    budget: usize,
}

impl Names {
    fn get(&mut self, table: &[u8], at: u32, what: impl Fn() -> String) -> Load<String> {
        let Some(tail) = table.get(at as usize..) else {
            return err(format!(
                "name offset 0x{at:X} of {} is outside its string table",
                what()
            ));
        };
        let end = tail.iter().position(|b| *b == 0);
        let Some(name) = end.and_then(|n| tail.get(..n)) else {
            return err(format!("the name of {} has no terminator", what()));
        };
        let Some(left) = self.budget.checked_sub(name.len()) else {
            return err("the names in the file take more space than the file allows");
        };
        self.budget = left;
        Ok(String::from_utf8_lossy(name).into_owned())
    }
}

/// The header fields that are used, with the extended numbering resolved.
struct Header {
    entry: u32,
    flags: u32,
    /// Offset and count.
    program_headers: (u32, u32),
    section_headers: (u32, u32),
    section_names: u32,
}

/// Purpose: Check everything about an ELF file before any of it reaches the simulated device.
/// Rationale: A small reader for one class, one byte order and one machine is easier to check
/// than a general object file library.
/// Requirements: None
/// Plans: 82@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: tricore-eabi-v2-3.pdf, 4.1 and 4.2
pub(crate) fn parse(file: &[u8]) -> Load<Elf> {
    let reader = Reader(file);
    let header = header(reader)?;
    let mut names = Names {
        budget: file.len().saturating_mul(4),
    };
    let mut notes = vec![];
    let sections = sections(reader, &header, &mut names)?;
    let mut segments = program_segments(reader, &header, &mut notes)?;
    if segments.iter().all(|s| s.file_size == 0) {
        segments = section_segments(&sections);
        notes.push("no program header has content, so the allocated sections are loaded".into());
    } else {
        skip_file_headers(&sections, &mut segments, &mut notes);
        note_unloaded(&sections, &segments, &mut notes);
    }
    let image = Image::new(Some(header.entry), blocks(reader, &segments)?)?;
    if image.blocks().is_empty() {
        return err("the file has nothing to load");
    }
    match Isa::from_flags(header.flags) {
        Some(isa @ (Isa::V1_1 | Isa::V1_8)) => notes.push(format!(
            "built for {isa}, whose instructions differ from TC1.6.2"
        )),
        None => notes.push(format!(
            "the processor flags 0x{:08X} name no known instruction set version",
            header.flags
        )),
        Some(_) => {}
    }
    let mut debug = vec![];
    for s in sections.iter().filter(|s| s.name.starts_with(".debug_")) {
        if s.flags & SHF_COMPRESSED != 0 {
            notes.push(format!("{} is compressed and was not read", s.name));
        } else if s.has_content() {
            let data = reader.bytes(s.offset.into(), s.size.into(), "a section")?;
            debug.push((s.name.clone(), data.to_vec()));
        }
    }
    Ok(Elf {
        image,
        flags: header.flags,
        segments,
        symbols: symbols(reader, &sections, &mut names)?,
        sections,
        debug,
        notes,
    })
}

/// Many headers can name the same bytes of the file, so the sum is checked before the copy.
fn blocks(reader: Reader, segments: &[Segment]) -> Load<Vec<Block>> {
    let total: u64 = segments.iter().map(|s| u64::from(s.file_size)).sum();
    if total > MAX_MEMORY {
        return err(format!(
            "the file loads {total} bytes, the limit is {MAX_MEMORY}"
        ));
    }
    segments
        .iter()
        .filter(|s| s.file_size > 0)
        .map(|s| {
            let data = reader.bytes(s.offset.into(), s.file_size.into(), "a segment")?;
            Ok(Block {
                address: s.physical_address,
                data: data.to_vec(),
            })
        })
        .collect()
}

fn header(reader: Reader) -> Load<Header> {
    let file = reader.0;
    let h = Record(file.get(..52).unwrap_or(file));
    let ident = |i: usize| file.get(i).copied().unwrap_or(0);
    match (ident(4), ident(5)) {
        (1, 1) => {}
        (2, _) => return err("a 64-bit ELF file. TriCore firmware is 32-bit"),
        (1, 2) => return err("a big-endian ELF file. TriCore firmware is little-endian"),
        (c, d) => return err(format!("unknown ELF class {c} or data encoding {d}")),
    }
    if h.0.len() < 52 {
        return err(format!(
            "the ELF header needs 52 bytes, the file has {}",
            file.len()
        ));
    }
    if ident(6) != 1 || h.word(20) != 1 {
        return err("unknown ELF version");
    }
    let machine = h.half(18);
    if machine != EM_TRICORE {
        return err(format!(
            "built for ELF machine {machine}, not for TriCore ({EM_TRICORE})"
        ));
    }
    match h.half(16) {
        2 => {}
        1 => return err("a relocatable object file. Link it first"),
        3 => return err("a shared object. Only programs with fixed addresses can run"),
        4 => return err("a core dump, not a program"),
        t => return err(format!("unknown ELF file type {t}")),
    }
    let (programs, sections) = (h.word(28), h.word(32));
    for (offset, size, expected, what) in [
        (programs, h.half(42), 32, "program"),
        (sections, h.half(46), 40, "section"),
    ] {
        if offset != 0 && size != expected {
            return err(format!(
                "{what} headers of {size} bytes, {expected} expected"
            ));
        }
    }
    // Counts that do not fit 16 bits are in the first section header.
    let first = match sections {
        0 => Record(&[]),
        at => Record(reader.bytes(at.into(), 40, "the section header table")?),
    };
    let extended = |value: u16, mark: u16, at: usize| match value {
        v if v == mark => first.word(at),
        v => v.into(),
    };
    Ok(Header {
        entry: h.word(24),
        flags: h.word(36),
        program_headers: match programs {
            0 => (0, 0),
            at => (at, extended(h.half(44), 0xFFFF, 28)),
        },
        section_headers: match sections {
            0 => (0, 0),
            at => (at, extended(h.half(48), 0, 20)),
        },
        section_names: extended(h.half(50), 0xFFFF, 24),
    })
}

/// Fails when the range does not fit 32 bits.
fn check_range(address: u32, size: u32, what: impl Fn() -> String) -> Load<()> {
    if u64::from(address) + u64::from(size) > 1 << 32 {
        return err(format!(
            "{} at 0x{address:08X} with {size} bytes passes the end of the address space",
            what()
        ));
    }
    Ok(())
}

fn program_segments(
    reader: Reader,
    header: &Header,
    notes: &mut Vec<String>,
) -> Load<Vec<Segment>> {
    let (offset, count) = header.program_headers;
    let table = reader.table(offset, count, 32, "the program header table")?;
    let mut out = vec![];
    for (i, h) in table.enumerate().filter(|(_, h)| h.word(0) == PT_LOAD) {
        let s = Segment {
            offset: h.word(4),
            virtual_address: h.word(8),
            physical_address: h.word(12),
            file_size: h.word(16),
            memory_size: h.word(20),
            flags: h.word(24),
        };
        let what = || format!("segment {i}");
        if s.file_size > s.memory_size {
            return err(format!(
                "segment {i} has {} bytes in the file and only {} in memory",
                s.file_size, s.memory_size
            ));
        }
        if s.memory_size == 0 {
            continue;
        }
        reader.bytes(s.offset.into(), s.file_size.into(), &what())?;
        check_range(s.virtual_address, s.memory_size, what)?;
        check_range(s.physical_address, s.file_size, what)?;
        out.push(s);
    }
    // ELF leaves the physical address unspecified for systems without one. No AURIX device has
    // memory at address 0, so zeros everywhere mean that the linker did not fill the field.
    if out.iter().all(|s| s.physical_address == 0) && out.iter().any(|s| s.virtual_address != 0) {
        notes.push("the physical addresses are all zero, so the virtual ones are used".into());
        for s in &mut out {
            s.physical_address = s.virtual_address;
        }
    }
    Ok(out)
}

/// Purpose: Load a program whose linker wrote no usable program headers, as TASKING can do.
/// Constraints: A section has one address, so initialized data is placed where the section says.
/// Requirements: None
/// Plans: 82@plans/20270101_013114_tricore-emulator-parallel-build.md
fn section_segments(sections: &[Section]) -> Vec<Segment> {
    sections
        .iter()
        .filter(|s| s.is_allocated() && s.kind != 0 && s.size > 0)
        .map(|s| Segment {
            offset: s.offset,
            virtual_address: s.address,
            physical_address: s.address,
            file_size: if s.has_content() { s.size } else { 0 },
            memory_size: s.size,
            // SHF_WRITE is bit 0.
            flags: 4 | (s.flags & 1) << 1 | u32::from(s.is_code()),
        })
        .collect()
}

/// Purpose: Load a program whose first segment also maps the headers of the file, as the default
/// linker script of tricore-elf-gcc makes it. They lie below the first section, often where the
/// device has no memory, and no program uses them.
/// Constraints: Only a segment from the start of the file with an allocated section in it changes.
/// Requirements: None
/// Plans: 39@plans/20270101_023010_examples-gcc-socketcan-dbc.md
fn skip_file_headers(sections: &[Section], segments: &mut [Segment], notes: &mut Vec<String>) {
    for s in segments.iter_mut().filter(|s| s.offset == 0) {
        let first = sections
            .iter()
            .filter(|c| c.is_allocated() && c.has_content() && c.offset > 0)
            .filter(|c| c.offset < s.file_size)
            .map(|c| c.offset)
            .min();
        let Some(skip) = first else { continue };
        notes.push(format!(
            "the {skip} bytes before the first section at 0x{:08X} are headers of the file and \
             are not loaded",
            s.physical_address.wrapping_add(skip)
        ));
        s.offset = skip;
        s.virtual_address = s.virtual_address.wrapping_add(skip);
        s.physical_address = s.physical_address.wrapping_add(skip);
        s.file_size -= skip;
        s.memory_size -= skip;
    }
}

/// Tells about content that the program headers leave out.
fn note_unloaded(sections: &[Section], segments: &[Segment], notes: &mut Vec<String>) {
    // Ranges of the file sorted by start, each with the furthest end of all ranges up to it.
    let end = |offset: u32, size: u32| u64::from(offset) + u64::from(size);
    let mut loaded: Vec<(u32, u64)> = segments
        .iter()
        .map(|s| (s.offset, end(s.offset, s.file_size)))
        .collect();
    loaded.sort_unstable();
    let mut furthest = 0;
    for r in &mut loaded {
        furthest = r.1.max(furthest);
        r.1 = furthest;
    }
    let missing = |s: &&Section| {
        let before = loaded.partition_point(|r| r.0 <= s.offset);
        let range = before.checked_sub(1).and_then(|i| loaded.get(i));
        let covered = range.is_some_and(|r| r.1 >= end(s.offset, s.size));
        s.is_allocated() && s.has_content() && !covered
    };
    let mut names = sections.iter().filter(missing).map(|s| s.name.as_str());
    if let Some(first) = names.next() {
        notes.push(format!(
            "{} allocated sections are in no segment and are not loaded, the first is '{first}'",
            1 + names.count()
        ));
    }
}

fn sections(reader: Reader, header: &Header, names: &mut Names) -> Load<Vec<Section>> {
    let (offset, count) = header.section_headers;
    let table = reader.table(offset, count, 40, "the section header table")?;
    let strings = match header.section_names {
        0 => None,
        i => match table.clone().nth(i as usize) {
            Some(h) if h.word(4) == SHT_STRTAB => Some(reader.bytes(
                h.word(16).into(),
                h.word(20).into(),
                "the section name table",
            )?),
            _ => return err("the section name table does not exist"),
        },
    };
    let mut out = vec![];
    for (i, h) in table.enumerate() {
        let kind = h.word(4);
        let s = Section {
            name: match (kind, strings) {
                // An inactive header has no name.
                (0, _) | (_, None) => String::new(),
                (_, Some(t)) => names.get(t, h.word(0), || format!("section {i}"))?,
            },
            kind,
            flags: h.word(8),
            address: h.word(12),
            offset: h.word(16),
            // The size of the inactive first header can be a section count.
            size: if kind == 0 { 0 } else { h.word(20) },
            link: h.word(24),
            entry_size: h.word(36),
        };
        let what = || format!("section {i} '{}'", s.name);
        if s.has_content() {
            reader.bytes(s.offset.into(), s.size.into(), &what())?;
        }
        if s.is_allocated() {
            check_range(s.address, s.size, what)?;
        }
        out.push(s);
    }
    Ok(out)
}

fn symbols(reader: Reader, sections: &[Section], names: &mut Names) -> Load<Symbols> {
    const ABSOLUTE: u16 = 0xFFF1;
    /// The section number is in another table. Only the reach of a label needs it.
    const EXTENDED: u16 = 0xFFFF;
    let mut out = vec![];
    for table in sections.iter().filter(|s| s.kind == SHT_SYMTAB) {
        if table.entry_size != 16 {
            return err(format!(
                "symbol entries of {} bytes, 16 expected",
                table.entry_size
            ));
        }
        let strings = match sections.get(table.link as usize) {
            Some(s) if s.kind == SHT_STRTAB => {
                reader.bytes(s.offset.into(), s.size.into(), "the symbol name table")?
            }
            _ => return err("the symbol table names no string table"),
        };
        let records = reader.table(table.offset, table.size / 16, 16, "the symbol table")?;
        for (i, r) in records.enumerate() {
            let info = r.word(12) as u8;
            let place = r.half(14);
            let kind = match info & 15 {
                0 => SymbolKind::Label,
                1 => SymbolKind::Object,
                2 => SymbolKind::Function,
                _ => continue,
            };
            let reserved = place >= 0xFF00 && place != ABSOLUTE && place != EXTENDED;
            if place == 0 || reserved || r.word(0) == 0 {
                continue;
            }
            let address = r.word(4);
            let home = sections.get(usize::from(place));
            // The GNU assembler leaves labels in .debug_str. Their values are offsets.
            if home.is_some_and(|s| !s.is_allocated()) {
                continue;
            }
            out.push(Symbol {
                name: names.get(strings, r.word(0), || format!("symbol {i}"))?,
                address,
                size: r.word(8),
                kind,
                global: info >> 4 != 0,
                absolute: place == ABSOLUTE,
                reach: home
                    .filter(|s| s.contains(address))
                    .map_or(1, |s| s.size - address.wrapping_sub(s.address)),
            });
        }
    }
    Ok(Symbols::new(out))
}
