//! Content rules of SRAM and flash regions.
use tricore_memory::{Access, BusErrorKind, Memory, MemoryError, Width};

const RAM: u32 = 0x7000_0000;
const ROM: u32 = 0xA000_0000;

fn flash() -> Memory {
    Memory::flash(ROM, 0x8000, 32, 0x4000)
}
fn word(m: &Memory, addr: u32) -> u64 {
    m.read(addr, Width::Word, Access::Read).unwrap().data
}

#[test]
fn sram_is_little_endian_at_every_width() {
    let mut m = Memory::sram(RAM, 64);
    m.write(RAM + 8, Width::Double, 0x8877_6655_4433_2211)
        .unwrap();
    assert_eq!(
        &m.bytes()[8..16],
        &[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88]
    );
    let read = |a, w| m.read(a, w, Access::Read).unwrap().data;
    assert_eq!(read(RAM + 9, Width::Byte), 0x22);
    assert_eq!(read(RAM + 10, Width::Half), 0x4433);
    assert_eq!(read(RAM + 10, Width::Word), 0x6655_4433);
}

#[test]
fn accesses_past_the_end_are_unmapped() {
    let mut m = Memory::sram(RAM, 16);
    let kind = |r: Result<_, tricore_memory::BusError>| r.unwrap_err().kind;
    assert_eq!(
        kind(m.read(RAM + 14, Width::Word, Access::Read)),
        BusErrorKind::Unmapped
    );
    assert_eq!(
        kind(m.read(RAM - 4, Width::Word, Access::Read)),
        BusErrorKind::Unmapped
    );
    assert_eq!(
        kind(m.write(RAM + 15, Width::Half, 0)),
        BusErrorKind::Unmapped
    );
    assert_eq!(m.peek(RAM + 16, Width::Byte), None);
    assert!(m.load(RAM + 12, &[0; 5]).is_err());
}

#[test]
fn flash_reads_zero_when_erased_and_programs_only_ones() {
    let mut m = flash();
    assert_eq!(word(&m, ROM), 0);
    m.program(ROM + 32, &[0x0F; 32]).unwrap();
    m.program(ROM + 32, &[0xF0; 32]).unwrap();
    assert_eq!(word(&m, ROM + 32), 0xFFFF_FFFF);
    m.program(ROM + 32, &[0; 32]).unwrap();
    assert_eq!(word(&m, ROM + 32), 0xFFFF_FFFF);
    m.program(ROM + 0x4000, &[1; 32]).unwrap();
    m.erase(ROM, 0x4000).unwrap();
    assert_eq!(word(&m, ROM + 32), 0);
    assert_eq!(word(&m, ROM + 0x4000), 0x0101_0101);
}

#[test]
fn flash_rejects_stores_and_partial_units() {
    let mut m = flash();
    assert_eq!(
        m.write(ROM, Width::Word, 1).unwrap_err().kind,
        BusErrorKind::Denied
    );
    assert!(matches!(
        m.program(ROM + 8, &[1; 32]),
        Err(MemoryError::Misaligned { .. })
    ));
    assert!(matches!(
        m.erase(ROM, 0x2000),
        Err(MemoryError::Misaligned { .. })
    ));
    assert_eq!(
        Memory::sram(RAM, 64).erase(RAM, 64),
        Err(MemoryError::NotFlash)
    );
}

#[test]
fn injected_errors_hit_only_their_bytes() {
    let mut m = Memory::sram(RAM, 64);
    m.inject_error(RAM + 8, 4).unwrap();
    let kind = |a, w| m.read(a, w, Access::Read).map_err(|e| e.kind);
    assert_eq!(kind(RAM + 4, Width::Double), Err(BusErrorKind::DataError));
    assert!(kind(RAM + 4, Width::Word).is_ok());
    assert!(kind(RAM + 12, Width::Word).is_ok());
    assert_eq!(m.peek(RAM + 8, Width::Word), Some(0));
    m.clear_errors();
    assert!(m.read(RAM + 8, Width::Word, Access::Read).is_ok());
}

#[test]
fn state_survives_a_snapshot() {
    let mut m = flash();
    m.load(ROM + 3, b"abc").unwrap();
    m.inject_error(ROM, 1).unwrap();
    let bytes = postcard::to_stdvec(&m).unwrap();
    assert_eq!(postcard::from_bytes::<Memory>(&bytes).unwrap(), m);
}
