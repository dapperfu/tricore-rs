//! The linker on a small object that is put together here, byte by byte.

use proptest::prelude::*;
use tricore_firmware::elf::{self, Elf};
use tricore_firmware::{LinkError, TC37X, link};

struct Input {
    name: &'static str,
    kind: u32,
    flags: u32,
    size: u32,
    data: Vec<u8>,
    link: u32,
    info: u32,
}

fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn section(name: &'static str, kind: u32, flags: u32, words: &[u32]) -> Input {
    let data = bytes(words);
    Input {
        name,
        kind,
        flags,
        size: data.len() as u32,
        data,
        link: 0,
        info: 0,
    }
}

fn code(name: &'static str, words: &[u32]) -> Input {
    section(
        name,
        elf::SHT_PROGBITS,
        elf::SHF_ALLOC | elf::SHF_EXEC,
        words,
    )
}

/// (name, section index, value)
type Sym = (&'static str, u16, u32);

/// Object with the given sections from index 1 on. Relocations are (offset, type, symbol
/// index, addend) and apply to section 1.
fn object(
    mut inputs: Vec<Input>,
    symbols: &[Sym],
    relocations: &[(u32, u32, u32, u32)],
) -> Vec<u8> {
    let symtab = inputs.len() as u32 + 2;
    let words: Vec<u32> = relocations
        .iter()
        .flat_map(|&(offset, kind, symbol, addend)| [offset, symbol << 8 | kind, addend])
        .collect();
    let mut rela = section(".rela", elf::SHT_RELA, 0, &words);
    (rela.link, rela.info) = (symtab, 1);
    inputs.push(rela);

    let mut names = vec![0];
    let mut table = vec![0; 16];
    for &(name, index, value) in symbols {
        table.extend(bytes(&[names.len() as u32, value, 0]));
        table.extend([0x10, 0]);
        table.extend(index.to_le_bytes());
        names.extend(name.bytes().chain([0]));
    }
    let mut table_section = section(".symtab", elf::SHT_SYMTAB, 0, &[]);
    (table_section.size, table_section.data) = (table.len() as u32, table);
    table_section.link = symtab + 1;
    inputs.push(table_section);
    for input in &inputs {
        names.extend(input.name.bytes().chain([0]));
    }
    let mut strings = section("", elf::SHT_STRTAB, 0, &[]);
    (strings.size, strings.data) = (names.len() as u32, names.clone());
    inputs.push(strings);

    let name_at = |name: &str| {
        let wanted: Vec<u8> = name.bytes().chain([0]).collect();
        names
            .windows(wanted.len())
            .position(|w| w == wanted)
            .unwrap() as u32
    };
    let mut body = vec![0; 52];
    let mut headers = vec![0; 40];
    for input in &inputs {
        let offset = body.len() as u32;
        body.extend(&input.data);
        headers.extend(bytes(&[
            name_at(input.name),
            input.kind,
            input.flags,
            0,
            offset,
            input.size,
            input.link,
            input.info,
            4,
            0,
        ]));
    }
    let table_at = body.len() as u32;
    body.extend(headers);
    let count = inputs.len() as u16 + 1;
    let mut header = vec![0x7F, b'E', b'L', b'F', 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    header.extend([1, 0, 44, 0]);
    header.extend(bytes(&[1, 0, 0, table_at, 0x10_0000]));
    for half in [52, 0, 0, 40, count, count - 1] {
        header.extend(half.to_le_bytes());
    }
    body[..52].copy_from_slice(&header);
    body
}

fn sample(relocations: &[(u32, u32, u32, u32)]) -> Vec<u8> {
    let mut bss = section(
        ".bss",
        elf::SHT_NOBITS,
        elf::SHF_ALLOC | elf::SHF_WRITE,
        &[],
    );
    bss.size = 8;
    object(
        vec![
            code(".start", &[0x6D, 0x2000_0091, 0x0000_22D9, 0]),
            code(".text", &[0x9000; 4]),
            section(
                ".data",
                elf::SHT_PROGBITS,
                elf::SHF_ALLOC | elf::SHF_WRITE,
                &[0x1111_1111, 0x2222_2222],
            ),
            bss,
        ],
        &[
            ("_start", 1, 0),
            ("function", 2, 8),
            ("variable", 3, 4),
            ("__data_load", 0, 0),
            ("missing", 0, 0),
        ],
        relocations,
    )
}

#[test]
fn sections_symbols_and_relocations_end_up_where_the_layout_says() {
    let file = link(
        &sample(&[
            (4, 6, 3, 0),  // movh.a %a2, hi:variable
            (8, 8, 3, 0),  // lea %a2, [%a2]lo:variable
            (12, 2, 4, 0), // .word __data_load
            (0, 82, 0, 0), // relaxation hint: no effect
        ]),
        &TC37X,
    )
    .unwrap();
    let elf = Elf::parse(&file).unwrap();
    assert_eq!(
        (elf.kind, elf.entry, elf.flags),
        (elf::ET_EXEC, 0xA000_0000, 0x10_0000)
    );
    assert_eq!(elf.symbol("function"), Some(0x8000_0208));
    assert_eq!(elf.symbol("variable"), Some(0x7000_0004));
    // .text takes 0x80000200..0x80000210, and the initial values follow.
    let placed: Vec<_> = elf
        .segments
        .iter()
        .map(|s| (s.vaddr, s.paddr, s.data.len(), s.memsz, s.flags))
        .collect();
    assert_eq!(
        placed,
        [
            (0xA000_0000, 0xA000_0000, 16, 16, 5),
            (0x8000_0200, 0x8000_0200, 16, 16, 5),
            (0x7000_0000, 0x8000_0210, 8, 8, 6),
            (0x7000_0008, 0x7000_0008, 0, 8, 6),
        ]
    );
    // hi = 0x7000 in bits 27:12; lo = 4 in bits 21:16.
    assert_eq!(
        elf.bytes(0xA000_0000, 16).unwrap(),
        bytes(&[0x6D, 0x2700_0091, 0x0004_22D9, 0x8000_0210])
    );
}

#[test]
fn errors_name_the_cause() {
    // The uncached entry is 512 MiB away from the cached code.
    let far = link(&sample(&[(0, 3, 2, 0)]), &TC37X).unwrap_err();
    assert_eq!(
        far.to_string(),
        ".start+0x0: value 0xe0000208 of function does not fit in the field"
    );
    let missing = link(&sample(&[(12, 2, 5, 0)]), &TC37X).unwrap_err();
    assert_eq!(missing, LinkError::Undefined("missing".into()));
    let small_data = link(&sample(&[(8, 5, 3, 0)]), &TC37X).unwrap_err();
    assert!(matches!(
        small_data,
        LinkError::UnsupportedRelocation {
            kind: 5,
            offset: 8,
            ..
        }
    ));
    let outside = link(&sample(&[(14, 2, 3, 0)]), &TC37X).unwrap_err();
    assert!(matches!(outside, LinkError::Malformed(_)));
    let no_symbol = link(&sample(&[(12, 2, 99, 0)]), &TC37X).unwrap_err();
    assert!(matches!(no_symbol, LinkError::Malformed(_)));
}

#[test]
fn layout_errors_name_the_section() {
    let start = || code(".start", &[0]);
    let entry = [("_start", 1, 0)];
    let unknown = object(vec![start(), code(".other", &[0])], &entry, &[]);
    assert_eq!(
        link(&unknown, &TC37X),
        Err(LinkError::NoRule(".other".into()))
    );
    let large = object(vec![start(), code(".start_cpu1", &[0; 9])], &entry, &[]);
    assert_eq!(
        link(&large, &TC37X),
        Err(LinkError::RegionFull {
            region: "start_cpu1",
            section: ".start_cpu1".into()
        })
    );
    let no_entry = object(vec![start()], &[], &[]);
    assert_eq!(
        link(&no_entry, &TC37X),
        Err(LinkError::Undefined("_start".into()))
    );
    let taken = object(vec![start()], &[("_start", 1, 0), ("__CSA0", 1, 0)], &[]);
    assert_eq!(
        link(&taken, &TC37X),
        Err(LinkError::Duplicate("__CSA0".into()))
    );
}

proptest! {
    #[test]
    fn damaged_objects_never_panic(at in 0usize..2000, value: u8, cut in 0usize..2000) {
        let mut file = sample(&[(4, 6, 3, 0), (12, 2, 4, 0)]);
        let at = at % file.len();
        file[at] = value;
        let _ = link(&file, &TC37X);
        file.truncate(cut);
        let _ = link(&file, &TC37X);
    }
}
