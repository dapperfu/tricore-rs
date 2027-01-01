mod common;

use common::{Builder, Part, link, put, word};
use proptest::prelude::*;
use tricore_debug::*;

/// Assembled from tests/data/blink.s.
const BLINK: &[u8] = include_bytes!("data/blink.o");

/// Code in flash, initialized data with its flash copy, and a cleared tail.
const PARTS: [Part; 2] = [
    Part {
        name: ".text",
        kind: 1,
        flags: 6,
        virtual_address: 0x8000_0020,
        physical_address: 0x8000_0020,
        data: &[0x0D, 0, 0xC0, 0x04],
        memory_size: 4,
    },
    Part {
        name: ".data",
        kind: 1,
        flags: 3,
        virtual_address: 0x7000_0000,
        physical_address: 0x8000_0100,
        data: &[1, 2, 3, 4],
        memory_size: 4,
    },
];
const BASE: Builder = Builder {
    entry: 0x8000_0020,
    flags: 0x0010_0000,
    parts: &PARTS,
    // A global function, and a linker-defined number.
    symbols: &[
        ("_start", 0x8000_0020, 4, 0x12, 1),
        ("__USTACK_SIZE", 0x800, 0, 0x10, 0xFFF1),
    ],
    program_headers: true,
};

fn refused(file: &[u8]) -> String {
    Firmware::parse(file).unwrap_err().0
}

#[test]
fn segments_load_at_physical_addresses() {
    let f = Firmware::parse(&BASE.build()).unwrap();
    assert_eq!(f.format, Format::Elf);
    assert_eq!(f.isa(), Some(Isa::V1_6_2));
    assert_eq!(f.image.entry, Some(0x8000_0020));
    assert_eq!(f.image.bytes(0x8000_0100, 4), Some(&[1, 2, 3, 4][..]));
    assert_eq!(f.image.bytes(0x7000_0000, 1), None);
    assert_eq!(f.segments[1].virtual_address, 0x7000_0000);
    assert_eq!(f.segments.len(), 2);
    assert_eq!(f.symbols.describe(0x8000_0022).unwrap(), "_start+0x2");
    assert!(f.symbols.by_name("__USTACK_SIZE").unwrap().absolute);
    assert_eq!(f.symbols.describe(0x800), None);
    assert!(f.notes.is_empty(), "{:?}", f.notes);
    assert!(f.lines().unwrap().is_empty());
}

#[test]
fn cleared_memory_is_not_part_of_the_image() {
    let mut bss = Part::code(0x7000_1000, &[]);
    (bss.kind, bss.memory_size) = (8, 0x100);
    let parts = [PARTS[0], bss];
    for program_headers in [true, false] {
        let file = Builder {
            parts: &parts,
            program_headers,
            ..BASE
        };
        let f = Firmware::parse(&file.build()).unwrap();
        assert_eq!(f.image.blocks().len(), 1);
        let s = f.segments[1];
        assert_eq!((s.file_size, s.memory_size), (0, 0x100));
    }
}

#[test]
fn files_without_program_headers_load_their_sections() {
    let parts = [PARTS[0]];
    let file = Builder {
        parts: &parts,
        program_headers: false,
        ..BASE
    };
    let f = Firmware::parse(&file.build()).unwrap();
    assert_eq!(f.image.bytes(0x8000_0020, 4), Some(PARTS[0].data));
    assert_eq!(f.segments[0].flags, 5);
    assert!(f.notes[0].contains("allocated sections"));
}

#[test]
fn zero_physical_addresses_fall_back_to_virtual_ones() {
    let parts = PARTS.map(|p| Part {
        physical_address: 0,
        ..p
    });
    let file = Builder {
        parts: &parts,
        ..BASE
    };
    let f = Firmware::parse(&file.build()).unwrap();
    assert_eq!(f.image.bytes(0x7000_0000, 4), Some(&[1, 2, 3, 4][..]));
    assert!(f.notes[0].contains("physical addresses"));
}

/// The default script of tricore-elf-gcc starts the first segment at the ELF header.
#[test]
fn headers_of_the_file_in_a_segment_are_not_loaded() {
    let mut file = BASE.build();
    // Header and two program headers: .text has its content at 52 + 2 * 32 = 116.
    for (at, value) in [
        (4, 0),
        (8, 0x8000_0020 - 116),
        (12, 0x8000_0020 - 116),
        (16, 120),
        (20, 120),
    ] {
        put(&mut file, 52 + at, &u32::to_le_bytes(value));
    }
    let f = Firmware::parse(&file).unwrap();
    assert_eq!(f.image.bytes(0x8000_0020, 4), Some(PARTS[0].data));
    assert_eq!(f.image.bytes(0x8000_001F, 1), None);
    assert_eq!(f.segments[0].physical_address, 0x8000_0020);
    assert_eq!((f.segments[0].offset, f.segments[0].file_size), (116, 4));
    assert!(f.notes[0].contains("headers"), "{:?}", f.notes);

    // Without a section table nothing tells where the headers end, so the segment stays whole.
    put(&mut file, 32, &[0; 4]);
    put(&mut file, 48, &[0; 4]);
    let f = Firmware::parse(&file).unwrap();
    assert_eq!(f.segments[0].physical_address, 0x8000_0020 - 116);
}

#[test]
fn sections_outside_all_segments_are_reported() {
    let mut file = BASE.build();
    // The second program header becomes PT_NULL.
    put(&mut file, 52 + 32, &[0]);
    let f = Firmware::parse(&file).unwrap();
    assert!(
        f.notes[0].starts_with("1 allocated sections"),
        "{:?}",
        f.notes
    );
    assert!(f.notes[0].contains("'.data'"));
}

#[test]
fn instruction_set_versions() {
    // EABI 2.3, table 7, and what the GNU assembler writes.
    for (flags, name) in [
        (0x8000_0000, "TC1.1"),
        (0x4000_0000, "TC1.2"),
        (0x2000_0000, "TC1.3"),
        (0x0080_0000, "TC1.3.1"),
        (0x0040_0000, "TC1.6"),
        (0x0020_0000, "TC1.6.1"),
        (0x0010_0000, "TC1.6.2"),
        (0x0008_0000, "TC1.8"),
        (0x6000_0000, "TC1.3"),
    ] {
        assert_eq!(Isa::from_flags(flags).unwrap().to_string(), name);
    }
    let f = Firmware::parse(&Builder { flags: 0, ..BASE }.build()).unwrap();
    assert_eq!(f.isa(), None);
    assert!(f.notes[0].contains("no known instruction set"));
}

#[test]
fn foreign_files_are_refused_with_a_reason() {
    let good = BASE.build();
    for (at, value, why) in [
        (4, 2, "64-bit"),
        (5, 2, "big-endian"),
        (6, 0, "version"),
        (16, 1, "relocatable"),
        (16, 3, "shared"),
        (18, 20, "machine 20"),
        (42, 56, "56 bytes"),
        (46, 64, "64 bytes"),
    ] {
        let mut file = good.clone();
        file[at] = value;
        let e = refused(&file);
        assert!(e.contains(why), "{e}");
    }
    assert!(refused(BLINK).contains("Link it first"));
    assert!(refused(b"").contains("neither"));
    assert!(refused(b"\x7FELF\x01\x01").contains("52 bytes"));
}

#[test]
fn damaged_tables_are_refused() {
    let good = BASE.build();
    let change = |at: usize, value: u32| {
        let mut file = good.clone();
        put(&mut file, at, &value.to_le_bytes());
        refused(&file)
    };
    let first = 52;
    assert!(change(first + 4, 0xFFFF_FFF0).contains("outside the file"));
    assert!(change(first + 16, 5).contains("only 4 in memory"));
    assert!(change(first + 8, 0xFFFF_FFFE).contains("address space"));
    assert!(change(first + 12, 0x8000_0102).contains("overlap"));
    assert!(change(28, 0xFFFF_0000).contains("program header table"));
    assert!(change(32, 0xFFFF_0000).contains("section header table"));
    let sections = word(&good, 32) as usize;
    // .symtab is section 3: its link, then its entry size.
    assert!(change(sections + 3 * 40 + 24, 1).contains("no string table"));
    assert!(change(sections + 3 * 40 + 36, 12).contains("12 bytes"));
    assert!(change(sections + 40, 0xFFFF).contains("string table"));
    assert!(refused(&good[..good.len() - 1]).contains("outside the file"));
}

fn blink() -> Vec<u8> {
    link(
        BLINK,
        &[
            (".text.main", 0x8000_0400),
            (".rodata", 0x8000_0500),
            (".bss.count", 0x7000_0000),
        ],
    )
}

#[test]
fn object_of_the_gnu_assembler() {
    let f = Firmware::parse(&blink()).unwrap();
    assert_eq!(f.isa(), Some(Isa::V1_6_2));
    // Opcodes as objdump shows them, and the relocated address of `main` in the table.
    assert_eq!(f.image.bytes(0x8000_0400, 2), Some(&[0x82, 0x02][..]));
    assert_eq!(
        f.image.bytes(0x8000_0500, 8),
        Some(&[0x44, 0x33, 0x22, 0x11, 0x00, 0x04, 0x00, 0x80][..])
    );
    let at = |a| f.symbols.describe(a);
    assert_eq!(at(0x8000_0408).unwrap(), "main+0x8");
    assert_eq!(at(0x8000_040C).unwrap(), "idle+0x2");
    // The section ends after the jump.
    assert_eq!(at(0x8000_0410), None);
    assert_eq!(at(0x8000_0504).unwrap(), "table+0x4");
    assert_eq!(at(0x7000_0007).unwrap(), "count+0x7");
    // Labels of .debug_str are no addresses.
    assert_eq!(at(0), None);
    let main = f.symbols.by_name("main").unwrap();
    assert_eq!((main.address, main.size), (0x8000_0400, 10));
    assert_eq!(main.kind, SymbolKind::Function);
}

#[test]
fn source_lines_of_the_gnu_assembler() {
    let f = Firmware::parse(&blink()).unwrap();
    let lines = f.lines().unwrap();
    assert!(lines.notes.is_empty(), "{:?}", lines.notes);
    let at = |a| lines.at(a).map(|l| (l.file, l.line, l.column));
    // The .loc directives of blink.s. Every instruction there is two bytes long.
    let (c, h) = ("/work/src/blink.c", "/work/src/port.h");
    assert_eq!(at(0x8000_03FF), None);
    assert_eq!(at(0x8000_0400), Some((c, 10, 0)));
    assert_eq!(at(0x8000_0402), Some((c, 11, 3)));
    assert_eq!(at(0x8000_0405), Some((c, 11, 3)));
    assert_eq!(at(0x8000_0406), Some((h, 7, 1)));
    assert_eq!(at(0x8000_0408), Some((c, 13, 1)));
    assert_eq!(at(0x8000_0410), None);
    assert_eq!(
        lines.addresses("blink.c", 11),
        Some((11, vec![0x8000_0402]))
    );
    // Line 12 has no code.
    assert_eq!(
        lines.addresses("src/blink.c", 12),
        Some((13, vec![0x8000_0408]))
    );
    assert_eq!(lines.addresses("port.h", 1), Some((7, vec![0x8000_0406])));
    assert_eq!(lines.addresses("link.c", 1), None);
    assert_eq!(lines.addresses("blink.c", 14), None);
}

#[test]
fn removed_functions_have_no_lines() {
    let file = link(BLINK, &[(".rodata", 0x8000_0500)]);
    let lines = Firmware::parse(&file).unwrap().lines().unwrap();
    assert!(lines.is_empty());
}

#[test]
fn damaged_line_information_is_a_note() {
    let mut file = blink();
    let f = Firmware::parse(&file).unwrap();
    let s = f.sections.iter().find(|s| s.name == ".debug_line");
    let at = s.unwrap().offset as usize;
    // The version of the line program.
    put(&mut file, at + 4, &[99]);
    let lines = Firmware::parse(&file).unwrap().lines().unwrap();
    assert!(lines.is_empty());
    assert_eq!(lines.notes.len(), 1);
}

fn exercise(file: &[u8]) {
    let Ok(f) = Firmware::parse(file) else {
        return;
    };
    for a in [0, 0x8000_0020, 0x8000_0404, u32::MAX] {
        f.symbols.describe(a);
        if let Ok(lines) = f.lines() {
            lines.at(a);
            lines.addresses("blink.c", 1);
        }
    }
    f.symbols.by_name("main");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn mutated_files_do_not_panic(
        real in any::<bool>(),
        changes in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 1..6),
        cut in prop::option::of(any::<prop::sample::Index>()),
    ) {
        let mut file = if real { blink() } else { BASE.build() };
        for (at, value) in changes {
            let at = at.index(file.len());
            file[at] = value;
        }
        if let Some(cut) = cut {
            file.truncate(cut.index(file.len()));
        }
        exercise(&file);
    }

    #[test]
    fn mutated_headers_do_not_panic(
        real in any::<bool>(),
        // A word of the ELF header, a program header, or a section header.
        changes in prop::collection::vec((0usize..250, any::<u32>(), 0u32..32), 1..4),
    ) {
        let mut file = if real { blink() } else { BASE.build() };
        let sections = word(&file, 32) as usize;
        for (at, value, shift) in changes {
            let at = match at {
                0..29 => at * 4,
                _ => sections + (at - 29) * 4,
            };
            if at + 4 <= file.len() && at >= 20 {
                put(&mut file, at, &(value >> shift).to_le_bytes());
            }
        }
        exercise(&file);
    }
}
