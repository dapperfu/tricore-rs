//! Writer for executables: one load segment per section, with all symbols.

use crate::elf::{self, EHDR, EM_TRICORE, ET_EXEC, IDENT, PHDR, SHDR, SYM};
use crate::error::LinkError;

pub(crate) struct OutSection {
    pub name: String,
    pub kind: u32,
    pub flags: u32,
    pub run: u32,
    pub load: u32,
    pub size: u32,
    pub align: u32,
    /// Empty for SHT_NOBITS.
    pub data: Vec<u8>,
}

pub(crate) struct OutSymbol {
    pub name: String,
    pub value: u32,
    pub size: u32,
    pub info: u8,
    pub other: u8,
    /// Index into the output sections, or `None` for an absolute symbol.
    pub section: Option<usize>,
    pub defined: bool,
}

impl OutSymbol {
    /// A global symbol without a section.
    pub(crate) fn absolute(name: &str, value: u32) -> Self {
        OutSymbol {
            name: name.into(),
            value,
            size: 0,
            info: GLOBAL,
            other: 0,
            section: None,
            defined: true,
        }
    }
    fn is_local(&self) -> bool {
        self.info < GLOBAL
    }
}

pub(crate) struct Image {
    pub flags: u32,
    pub entry: u32,
    pub sections: Vec<OutSection>,
    pub symbols: Vec<OutSymbol>,
}

/// STB_GLOBAL with STT_NOTYPE.
const GLOBAL: u8 = 1 << 4;
const ALIGN: usize = 4;

#[derive(Default)]
struct Strings(Vec<u8>);

impl Strings {
    fn add(&mut self, text: &str) -> u32 {
        if self.0.is_empty() {
            self.0.push(0);
        }
        if text.is_empty() {
            return 0;
        }
        let at = self.0.len() as u32;
        self.0.extend_from_slice(text.as_bytes());
        self.0.push(0);
        at
    }
}

fn halves(out: &mut Vec<u8>, values: &[u16]) {
    values.iter().for_each(|v| out.extend(v.to_le_bytes()));
}
fn words(out: &mut Vec<u8>, values: &[u32]) {
    values.iter().for_each(|v| out.extend(v.to_le_bytes()));
}

/// Appends at the next word boundary and returns the file offset.
fn append(out: &mut Vec<u8>, data: &[u8]) -> u32 {
    out.resize(out.len().next_multiple_of(ALIGN), 0);
    let at = out.len() as u32;
    out.extend_from_slice(data);
    at
}

pub(crate) fn executable(image: &Image) -> Result<Vec<u8>, LinkError> {
    // The null section, then the image's, then .symtab, .strtab and .shstrtab.
    let symtab = image.sections.len() + 1;
    let count = u16::try_from(symtab + 3).map_err(|_| LinkError::Malformed("too many sections"))?;
    let segments = count - 4;

    let mut names = Strings::default();
    let mut headers = Vec::new();
    words(&mut headers, &[0; SHDR / 4]);
    let mut programs = Vec::new();
    let mut body = vec![0; EHDR + usize::from(segments) * PHDR];
    for s in &image.sections {
        let offset = append(&mut body, &s.data);
        let access = 4 | (s.flags & elf::SHF_WRITE) << 1 | (s.flags & elf::SHF_EXEC) >> 2;
        let filled = s.data.len() as u32;
        words(
            &mut programs,
            &[
                elf::PT_LOAD,
                offset,
                s.run,
                s.load,
                filled,
                s.size,
                access,
                ALIGN as u32,
            ],
        );
        words(
            &mut headers,
            &[
                names.add(&s.name),
                s.kind,
                s.flags,
                s.run,
                offset,
                s.size,
                0,
                0,
                s.align,
                0,
            ],
        );
    }

    let (symbols, strings, locals) = symbol_table(&image.symbols);
    let offset = append(&mut body, &symbols);
    let size = symbols.len() as u32;
    words(
        &mut headers,
        &[
            names.add(".symtab"),
            elf::SHT_SYMTAB,
            0,
            0,
            offset,
            size,
            symtab as u32 + 1,
            locals,
            4,
            SYM as u32,
        ],
    );
    let offset = append(&mut body, &strings);
    let string_table = |name, offset, size| [name, elf::SHT_STRTAB, 0, 0, offset, size, 0, 0, 1, 0];
    words(
        &mut headers,
        &string_table(names.add(".strtab"), offset, strings.len() as u32),
    );
    let name = names.add(".shstrtab");
    let offset = append(&mut body, &names.0);
    words(
        &mut headers,
        &string_table(name, offset, names.0.len() as u32),
    );
    let table = append(&mut body, &headers);

    let mut header = IDENT.to_vec();
    header.resize(16, 0);
    halves(&mut header, &[ET_EXEC, EM_TRICORE]);
    words(
        &mut header,
        &[1, image.entry, EHDR as u32, table, image.flags],
    );
    halves(
        &mut header,
        &[
            EHDR as u16,
            PHDR as u16,
            segments,
            SHDR as u16,
            count,
            count - 1,
        ],
    );
    body[..EHDR].copy_from_slice(&header);
    body[EHDR..EHDR + programs.len()].copy_from_slice(&programs);
    Ok(body)
}

/// Symbol table, its strings, and the number of leading local symbols.
fn symbol_table(symbols: &[OutSymbol]) -> (Vec<u8>, Vec<u8>, u32) {
    let mut table = vec![0; SYM];
    let mut strings = Strings::default();
    strings.add("");
    // Nameless symbols stand for input sections, which have their own headers now.
    let kept = || symbols.iter().filter(|s| s.defined && !s.name.is_empty());
    let locals = kept().filter(|s| s.is_local());
    let globals = kept().filter(|s| !s.is_local());
    for s in locals.chain(globals) {
        words(&mut table, &[strings.add(&s.name), s.value, s.size]);
        table.extend([s.info, s.other]);
        let index = s.section.map_or(elf::SHN_ABS, |i| i as u16 + 1);
        halves(&mut table, &[index]);
    }
    let locals = kept().filter(|s| s.is_local()).count() as u32 + 1;
    (table, strings.0, locals)
}
