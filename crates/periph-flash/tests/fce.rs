//! The FCE against the published results of the FCE_CRC_1 code examples and CRC catalogues.
use periph_flash::fce::{Fce, KERNELS};
use sim_kernel::SimTime;
use sim_periph::{Ctx, Effect, IrqLine, Peripheral, ResetKind};
use tricore_memory::{BusErrorKind, Width};

const IR: u32 = 0x100;
const RES: u32 = 0x104;
const CFG: u32 = 0x108;
const STS: u32 = 0x10C;
const LENGTH: u32 = 0x110;
const CHECK: u32 = 0x114;
const CRC: u32 = 0x118;
const CTR: u32 = 0x11C;
const MAGIC: u32 = 0xFACE_CAFE;

/// g_checkData of FCE_CRC.c.
const DATA: [u32; 25] = [
    0xbe9957bb, 0x1c706c1e, 0x14c3db3f, 0x7fb17a93, 0xb0d9d5a7, 0x768093e0, 0x88b206a0, 0xc51299e4,
    0xe8a97d48, 0x89367f27, 0x70095984, 0xec030f75, 0xdc22f8d4, 0xd951407b, 0x34ae18c6, 0x4d47ba7d,
    0x0e2e4622, 0x4a2e90d3, 0xdaec3752, 0xcd3ed11c, 0x36b416b7, 0x8ea28658, 0xdd37eee3, 0x23928b62,
    0x84eb4b22,
];
/// CCE, REFIN, REFOUT and XSEL with the length, configuration and bus error interrupts.
const ILLD_CFG: u32 = 0x71E;

struct Bench(Fce);

impl Bench {
    fn new() -> Self {
        let mut b = Bench(Fce::new());
        b.write(0, 0);
        b
    }
    fn access(&mut self, at: u32, width: Width, v: u32) -> Vec<Effect> {
        let mut ctx = Ctx::new(SimTime::ZERO);
        self.0.write(at, width, v, &mut ctx).unwrap();
        ctx.into_effects()
    }
    fn write(&mut self, at: u32, v: u32) -> Vec<Effect> {
        self.access(at, Width::Word, v)
    }
    fn read(&mut self, at: u32) -> u32 {
        let mut ctx = Ctx::new(SimTime::ZERO);
        self.0.read(at, Width::Word, &mut ctx).unwrap()
    }
    /// The register writes of IfxFce_Crc_initCrc and IfxFce_Crc_calculateCrc.
    fn start(&mut self, cfg: u32, length: u32, check: u32, start: u32) {
        self.write(CFG, cfg);
        self.write(LENGTH, MAGIC);
        self.write(LENGTH, length);
        self.write(CHECK, MAGIC);
        self.write(CHECK, check);
        self.write(CRC, start);
    }
}

#[test]
fn the_crc32_example_passes_its_check() {
    let mut b = Bench::new();
    b.start(ILLD_CFG | 1, 25, 0xD95D_EF75, 0);
    for w in DATA {
        assert_eq!(b.write(IR, w), []);
    }
    assert_eq!(b.read(RES), 0xD95D_EF75);
    assert_eq!((b.read(STS), b.read(LENGTH)), (0, 0));
}

#[test]
fn a_wrong_check_value_raises_the_mismatch_interrupt_at_the_end() {
    let mut b = Bench::new();
    b.start(ILLD_CFG | 1, 25, 0xAC, 0);
    let served: usize = DATA.iter().map(|w| b.write(IR, *w).len()).sum();
    assert_eq!((served, b.read(STS), b.read(0x20)), (1, 1, 1));
    assert_eq!(b.0.irq_line("SRC_FCE"), Some(IrqLine(0)));
    b.write(STS, 1);
    assert_eq!((b.read(STS), b.read(0x20)), (0, 0));
}

#[test]
fn the_16_and_8_bit_examples_give_their_results() {
    let mut b = Bench::new();
    b.start(ILLD_CFG | 2 << 16, 50, 0xDA6F, 0);
    for w in DATA {
        b.access(IR, Width::Half, w & 0xFFFF);
        b.access(IR, Width::Half, w >> 16);
    }
    assert_eq!((b.read(RES), b.read(STS)), (0xDA6F, 0));

    b.start(ILLD_CFG | 3 << 16, 100, 0x61, 0);
    for byte in DATA.iter().flat_map(|w| w.to_le_bytes()) {
        b.access(IR, Width::Byte, byte.into());
    }
    assert_eq!((b.read(RES), b.read(STS)), (0x61, 0));
}

/// The CRC of "123456789" in the catalogues, before reflection and inversion of the result.
#[test]
fn kernels_give_the_catalogue_check_values() {
    let run = |k: usize, init: u32, reflect: bool| {
        b"123456789".iter().fold(init, |crc, b| {
            KERNELS[k].step(crc, if reflect { b.reverse_bits() } else { *b })
        })
    };
    assert_eq!(!run(0, !0, true).reverse_bits(), 0xCBF4_3926);
    assert_eq!(!run(1, !0, true).reverse_bits(), 0x1697_D06A);
    assert_eq!(run(2, 0xFFFF, false), 0x29B1);
    assert_eq!(run(3, 0xFF, false) ^ 0xFF, 0x4B);
}

/// zlib.crc32(b"12345678") in Python is 0x9AE0DAAF. BYTESWAP takes a little endian word in
/// memory order.
#[test]
fn byte_swap_takes_text_in_memory_order() {
    let mut b = Bench::new();
    b.start(0xF00, 0, 0, !0);
    for w in [*b"1234", *b"5678"] {
        b.write(IR, u32::from_le_bytes(w));
    }
    assert_eq!(b.read(RES), 0x9AE0_DAAF);
}

#[test]
fn length_errors_reload_and_forced_errors() {
    let mut b = Bench::new();
    b.start(ILLD_CFG, 1, 0, 0);
    b.write(IR, 0);
    assert_eq!(b.write(IR, 0).len(), 1);
    assert_eq!(b.read(STS) & 4, 4);

    b.start(ILLD_CFG | 1 << 5, 2, 0, 0);
    b.write(IR, 0);
    b.write(IR, 0);
    assert_eq!(b.read(LENGTH), 2);

    b.write(STS, 0xF);
    assert_eq!(b.write(CTR, 2).len(), 1);
    assert_eq!(b.read(STS), 2);
    b.access(IR, Width::Half, 0);
    assert_eq!(b.read(STS), 2 | 8);
}

#[test]
fn unexplained_accesses_stop_instead_of_guessing() {
    let mut b = Bench::new();
    for (at, v) in [(LENGTH, 5), (CHECK, 5), (CFG, 4 << 16)] {
        let mut ctx = Ctx::new(SimTime::ZERO);
        let e = b.0.write(at, Width::Word, v, &mut ctx).unwrap_err();
        assert!(matches!(e.kind, BusErrorKind::Unsupported { .. }));
    }
}

#[test]
fn a_kernel_reset_clears_the_channels_and_a_snapshot_restores_them() {
    let mut b = Bench::new();
    b.start(ILLD_CFG, 2, 7, 1);
    let saved = b.0.save();
    b.write(0xF4, 1);
    b.write(0xF0, 1);
    assert_eq!((b.read(0xF4), b.read(CHECK), b.read(CRC)), (2, 0, 0));
    b.write(0xEC, 1);
    assert_eq!(b.read(0xF4), 0);
    b.0.load(&saved).unwrap();
    assert_eq!((b.read(CHECK), b.read(LENGTH)), (7, 2));
    b.0.reset(ResetKind::Application, &mut Ctx::new(SimTime::ZERO));
    assert_eq!(b.read(0), 3);
    assert!(b.0.load(&[1]).is_err());
}
