//! Builds ELF files: from nothing, and from a relocatable object of the GNU assembler.

pub fn half(file: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(*file[at..].first_chunk().unwrap())
}
pub fn word(file: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(*file[at..].first_chunk().unwrap())
}
pub fn put(file: &mut [u8], at: usize, bytes: &[u8]) {
    file[at..at + bytes.len()].copy_from_slice(bytes);
}

#[derive(Clone, Copy)]
pub struct Part<'a> {
    pub name: &'a str,
    /// Section type: 1 has content, 8 has none.
    pub kind: u32,
    pub flags: u32,
    pub virtual_address: u32,
    pub physical_address: u32,
    pub data: &'a [u8],
    pub memory_size: u32,
}

impl<'a> Part<'a> {
    pub fn code(address: u32, data: &'a [u8]) -> Self {
        Part {
            name: ".text",
            kind: 1,
            flags: 6,
            virtual_address: address,
            physical_address: address,
            data,
            memory_size: data.len() as u32,
        }
    }
}

/// Name, value, size, type and binding as `st_info`, section number.
pub type Entry<'a> = (&'a str, u32, u32, u8, u16);

#[derive(Clone, Copy)]
pub struct Builder<'a> {
    pub entry: u32,
    pub flags: u32,
    pub parts: &'a [Part<'a>],
    pub symbols: &'a [Entry<'a>],
    pub program_headers: bool,
}

impl Builder<'_> {
    /// Layout: header, program headers, contents, symbols, strings, section headers.
    /// The section numbers are 1.. for the parts, then .symtab, .strtab.
    pub fn build(&self) -> Vec<u8> {
        let words = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let phnum = if self.program_headers {
            self.parts.len()
        } else {
            0
        };
        let mut file = vec![0; 52 + 32 * phnum];
        let mut strings = vec![0u8];
        let mut name = |s: &str| {
            let at = strings.len() as u32;
            strings.extend(s.bytes());
            strings.push(0);
            at
        };
        let mut headers = vec![0; 40];
        for (i, p) in self.parts.iter().enumerate() {
            let (at, len) = (file.len() as u32, p.data.len() as u32);
            file.extend(p.data);
            if self.program_headers {
                let h = [
                    1,
                    at,
                    p.virtual_address,
                    p.physical_address,
                    len,
                    p.memory_size,
                    5,
                    1,
                ];
                put(&mut file, 52 + 32 * i, &words(&h));
            }
            headers.extend(words(&[
                name(p.name),
                p.kind,
                p.flags,
                p.virtual_address,
                at,
                p.memory_size,
                0,
                0,
                1,
                0,
            ]));
        }
        let at = file.len() as u32;
        file.extend([0; 16]);
        for (n, value, size, info, section) in self.symbols {
            file.extend(words(&[name(n), *value, *size]));
            file.extend([*info, 0]);
            file.extend(section.to_le_bytes());
        }
        let size = file.len() as u32 - at;
        let link = self.parts.len() as u32 + 2;
        headers.extend(words(&[name(".symtab"), 2, 0, 0, at, size, link, 1, 4, 16]));
        let strtab = name(".strtab");
        let at = file.len() as u32;
        file.extend(&strings);
        headers.extend(words(&[
            strtab,
            3,
            0,
            0,
            at,
            strings.len() as u32,
            0,
            0,
            1,
            0,
        ]));
        let sections = file.len() as u32;
        file.extend(&headers);

        put(&mut file, 0, b"\x7FELF\x01\x01\x01");
        put(&mut file, 16, &[2, 0, 44, 0]);
        let phoff = if self.program_headers { 52 } else { 0 };
        put(
            &mut file,
            20,
            &words(&[1, self.entry, phoff, sections, self.flags]),
        );
        let halves = [
            52,
            32,
            phnum as u16,
            40,
            self.parts.len() as u16 + 3,
            self.parts.len() as u16 + 2,
        ];
        let halves: Vec<u8> = halves.iter().flat_map(|h| h.to_le_bytes()).collect();
        put(&mut file, 40, &halves);
        file
    }
}

/// Gives the named sections of an object file their addresses and makes it an executable
/// without program headers. Only R_TRICORE_32ABS (2) is applied; R_TRICORE_RELAX and a relative
/// jump inside its section need nothing.
pub fn link(object: &[u8], places: &[(&str, u32)]) -> Vec<u8> {
    let mut file = object.to_vec();
    let headers = word(&file, 32) as usize;
    let count = usize::from(half(&file, 48));
    let header = |i: usize| headers + 40 * i;
    let names = word(object, header(half(object, 50).into()) + 16) as usize;
    let name = |i: usize| {
        let tail = &object[names + word(object, header(i)) as usize..];
        let len = tail.iter().position(|b| *b == 0).unwrap();
        std::str::from_utf8(&tail[..len]).unwrap()
    };
    let address = |i: usize| {
        let place = places.iter().find(|(n, _)| *n == name(i));
        place.map_or(0, |(_, a)| *a)
    };
    let kind = |i: usize| word(object, header(i) + 4);
    let offset = |i: usize| word(object, header(i) + 16) as usize;
    let size = |i: usize| word(object, header(i) + 20) as usize;
    for i in 0..count {
        put(&mut file, header(i) + 12, &address(i).to_le_bytes());
    }
    let symtab = (0..count).find(|i| kind(*i) == 2).unwrap();
    for s in (offset(symtab)..offset(symtab) + size(symtab)).step_by(16) {
        let section = usize::from(half(object, s + 14));
        if section < count {
            let value = word(object, s + 4) + address(section);
            put(&mut file, s + 4, &value.to_le_bytes());
        }
    }
    for i in (0..count).filter(|i| kind(*i) == 4) {
        let target = offset(word(object, header(i) + 28) as usize);
        for r in (offset(i)..offset(i) + size(i)).step_by(12) {
            let info = word(object, r + 4);
            if info & 0xFF == 2 {
                let symbol = offset(symtab) + 16 * (info >> 8) as usize;
                let value = word(&file, symbol + 4).wrapping_add(word(object, r + 8));
                let at = target + word(object, r) as usize;
                put(&mut file, at, &value.to_le_bytes());
            }
        }
    }
    put(&mut file, 16, &[2, 0]);
    file
}
