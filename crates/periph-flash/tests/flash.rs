//! Replays the register traffic of iLLD's IfxFlash functions, with a memory as the array.
use periph_flash::flash::{
    ARRAY_CHANNEL, ArrayReply, ArrayRequest, DataError, Dmu, FlashFault, TC37X_BANKS, Timing,
};
use sim_kernel::SimTime;
use sim_periph::{Ctx, Effect, IrqLine, Peripheral, Requester, ResetKind, Token};
use tricore_memory::{Access, BusErrorKind, Memory, Width};

const STATUS: u32 = 0x10;
const OPERATION: u32 = 0x18;
const PROTECT: u32 = 0x1C;
const EER: u32 = 0x30;
const ERRSR: u32 = 0x34;
const SUSPEND: u32 = 0xF0;
const SQER: u32 = 2;
const PROER: u32 = 4;
const PVER: u32 = 8;
const EVER: u32 = 16;
const US: u64 = 1_000_000;

/// The addresses and the data of Flash_Programming_1_KIT_TC375_LK.
const PF: u32 = 0xA00E_0000;
const DF: u32 = 0xAF00_0000;
const WORD: u32 = 0x0773_8135;

/// The smallest device that serves the array protocol.
struct Bench {
    dmu: Dmu,
    program: Memory,
    data: Memory,
    now: SimTime,
    timers: Vec<(SimTime, Token)>,
    services: Vec<IrqLine>,
    safety_open: bool,
}

impl Bench {
    fn new() -> Self {
        Bench {
            dmu: Dmu::new(TC37X_BANKS, Timing::DATA_SHEET),
            program: Memory::flash(0xA000_0000, 0x30_0000, 32, 16 << 10),
            data: Memory::flash(DF, 256 << 10, 8, 4 << 10),
            now: SimTime::ZERO,
            timers: Vec::new(),
            services: Vec::new(),
            safety_open: true,
        }
    }
    fn with<T>(&mut self, f: impl FnOnce(&mut Dmu, &mut Ctx) -> T) -> T {
        let by = Requester {
            safety_open: self.safety_open,
            ..Requester::OPEN
        };
        let mut ctx = Ctx::with_requester(self.now, by);
        let out = f(&mut self.dmu, &mut ctx);
        self.apply(ctx);
        out
    }
    fn apply(&mut self, ctx: Ctx) {
        for effect in ctx.into_effects() {
            match effect {
                Effect::Schedule { at, token } => {
                    self.timers.retain(|t| t.1 != token);
                    self.timers.push((at, token));
                }
                Effect::Cancel { token } => self.timers.retain(|t| t.1 != token),
                Effect::Service { line } => self.services.push(line),
                Effect::Frame { channel, bytes } => {
                    assert_eq!(channel, ARRAY_CHANNEL);
                    let request = ArrayRequest::decode(&bytes).unwrap();
                    let program = request.addr() >> 24 == 0xA0;
                    let memory = if program {
                        &mut self.program
                    } else {
                        &mut self.data
                    };
                    let reply = request.apply(memory).encode();
                    let mut ctx = Ctx::new(self.now);
                    self.dmu.frame(channel, &reply, &mut ctx);
                    self.apply(ctx);
                }
                other => panic!("{other:?}"),
            }
        }
    }
    fn read(&mut self, at: u32) -> u32 {
        self.with(|d, ctx| d.read(at, Width::Word, ctx)).unwrap()
    }
    fn write(&mut self, at: u32, v: u32) {
        self.with(|d, ctx| d.write(at, Width::Word, v, ctx))
            .unwrap();
    }
    fn cycle(&mut self, at: u32, v: u32) {
        self.with(|d, ctx| d.command(at, Width::Word, v.into(), ctx))
            .unwrap();
    }
    fn long(&mut self, addr: u32, count: u32, group: u32, code: u32) {
        self.cycle(0xAA50, addr);
        self.cycle(0xAA58, count);
        self.cycle(0xAAA8, group);
        self.cycle(0xAAA8, code);
    }
    fn load_2x32(&mut self, low: u32, high: u32) {
        self.cycle(0x55F0, low);
        self.cycle(0x55F4, high);
    }
    /// Lets time pass up to the next event. Returns the microseconds.
    fn step(&mut self) -> u64 {
        self.timers.sort();
        let (at, token) = self.timers.remove(0);
        let passed = at.since(self.now).unwrap();
        self.now = at;
        self.with(|d, ctx| d.event(token, ctx));
        passed / US
    }
    /// Programs one page with `WORD` in all words.
    fn write_page(&mut self, addr: u32, once: bool) {
        let program = addr >> 24 == 0xA0;
        self.cycle(0x5554, if program { 0x50 } else { 0x5D });
        for _ in 0..if program { 4 } else { 1 } {
            self.load_2x32(WORD, WORD);
        }
        self.long(addr, 0, 0xA0, if once { 0xA8 } else { 0xAA });
    }
    fn program_word(&self, addr: u32) -> u64 {
        self.program.peek(addr, Width::Word).unwrap()
    }
}

#[test]
fn the_program_flash_example_erases_and_writes_two_pages() {
    let mut b = Bench::new();
    b.program.load(PF, &[0xFF; 64]).unwrap();

    b.long(PF, 1, 0x80, 0x50);
    assert_eq!((b.read(STATUS), b.read(OPERATION)), (1 << 2, 2));
    assert!(!b.dmu.readable(PF) && !b.dmu.readable(0x800E_0000) && b.dmu.readable(DF));
    assert_eq!(b.program_word(PF), 0xFFFF_FFFF);
    assert_eq!(b.step(), 500_000);
    assert_eq!((b.read(STATUS), b.program_word(PF)), (0, 0));

    for page in [PF, PF + 32] {
        b.cycle(0x5554, 0x50);
        assert_eq!(b.read(STATUS), 1 << 21);
        for _ in 0..4 {
            b.load_2x32(WORD, WORD);
        }
        b.long(page, 0, 0xA0, 0xAA);
        assert_eq!(b.read(STATUS), 1 << 2);
        assert_eq!(b.step(), 80);
    }
    for at in (0..64).step_by(4) {
        assert_eq!(b.program_word(PF + at), WORD.into());
    }
    assert_eq!(b.program_word(PF + 64), 0);
    assert_eq!((b.read(ERRSR), b.read(OPERATION)), (0, 3));
}

#[test]
fn the_data_flash_example_writes_eight_pages() {
    let mut b = Bench::new();
    b.data.load(DF, &[0xFF; 4096]).unwrap();
    b.long(DF, 1, 0x80, 0x50);
    assert_eq!(b.read(STATUS), 1);
    b.step();
    for page in 0..8 {
        b.write_page(DF + page * 8, false);
        assert_eq!((b.read(STATUS), b.step()), (1, 75));
    }
    let word = |at| b.data.peek(DF + at, Width::Word);
    assert_eq!((word(60), word(64)), (Some(WORD.into()), Some(0)));
}

/// iLLD_TC3XX_ADS_Verify_PFlash_Erase: EVER is 0 after the erase and 1 after programming.
#[test]
fn erase_verification_reports_a_programmed_sector() {
    let mut b = Bench::new();
    b.long(PF, 1, 0x80, 0x5F);
    assert_eq!((b.step(), b.read(ERRSR)), (360, 0));
    b.write_page(PF, false);
    b.step();
    b.long(PF, 1, 0x80, 0x5F);
    b.step();
    assert_eq!(b.read(ERRSR), EVER);
    b.cycle(0x5554, 0xFA);
    b.long(PF, 0, 0x80, 0x56);
    assert_eq!((b.step(), b.read(ERRSR)), (10, EVER));
    b.write(0x38, EVER);
    b.long(PF + 1024, 0, 0x80, 0x58);
    assert_eq!((b.step(), b.read(ERRSR)), (30, 0));
}

#[test]
fn write_once_leaves_a_used_page_alone() {
    let mut b = Bench::new();
    b.write_page(PF, true);
    assert_eq!((b.step(), b.read(ERRSR)), (100, 0));
    b.write_page(PF, true);
    b.step();
    assert_eq!(b.read(ERRSR), PVER | EVER);
}

#[test]
fn a_burst_takes_32_loads_of_64_bits() {
    let mut b = Bench::new();
    b.cycle(0x5554, 0x50);
    for i in 0..32 {
        b.with(|d, ctx| d.command(0x55F0, Width::Double, i, ctx))
            .unwrap();
    }
    b.long(PF, 0, 0xA0, 0xA6);
    assert_eq!(b.step(), 220);
    assert_eq!(b.program_word(PF + 31 * 8), 31);
}

#[test]
fn sequence_errors() {
    type Act = fn(&mut Bench);
    let cases: [(&str, Act); 9] = [
        ("load outside of page mode", |b| b.load_2x32(0, 0)),
        ("write outside of page mode", |b| b.long(PF, 0, 0xA0, 0xAA)),
        ("page mode of the other technology", |b| {
            b.cycle(0x5554, 0x5D);
            b.load_2x32(0, 0);
            b.long(PF, 0, 0xA0, 0xAA);
        }),
        ("more data than a page", |b| {
            b.cycle(0x5554, 0x5D);
            b.load_2x32(0, 0);
            b.load_2x32(0, 0);
            b.long(DF, 0, 0xA0, 0xAA);
        }),
        ("unaligned sector", |b| b.long(PF + 32, 1, 0x80, 0x50)),
        ("no sector", |b| b.long(PF, 0, 0x80, 0x50)),
        ("count beyond the bank", |b| b.long(PF, !0, 0x80, 0x50)),
        ("across a physical sector", |b| {
            b.long(0xA00F_C000, 2, 0x80, 0x50)
        }),
        ("address without flash", |b| {
            b.long(0xA060_0000, 1, 0x80, 0x50)
        }),
    ];
    for (name, act) in cases {
        let mut b = Bench::new();
        act(&mut b);
        assert_eq!((b.read(ERRSR), b.timers.len()), (SQER, 0), "{name}");
    }
}

#[test]
fn a_command_during_an_operation_is_a_sequence_error() {
    let mut b = Bench::new();
    b.long(PF, 1, 0x80, 0x50);
    b.long(DF, 1, 0x80, 0x50);
    assert_eq!((b.read(ERRSR), b.read(STATUS)), (SQER, 1 << 2));
}

#[test]
fn program_flash_needs_the_safety_endinit_and_open_sectors() {
    let mut b = Bench::new();
    b.safety_open = false;
    b.long(PF, 1, 0x80, 0x50);
    assert_eq!((b.read(ERRSR), b.timers.len()), (PROER, 0));
    b.safety_open = true;
    b.cycle(0x5554, 0xFA);

    // Sector 56 holds 0xA00E0000: bit 24 of PROCON_P1.
    assert!(b.dmu.install(0x1_0004, 1 << 24));
    b.with(|d, ctx| d.reset(ResetKind::Application, ctx));
    b.long(PF, 1, 0x80, 0x50);
    assert_eq!(b.read(ERRSR), PROER);

    b.dmu.set_password(16, [1, 2, 3, 4, 5, 6, 7, 8]);
    b.cycle(0x553C, 16);
    for w in 1..=8 {
        b.cycle(0x553C, w);
    }
    assert_eq!(b.read(PROTECT), 0x301);
    b.long(PF, 1, 0x80, 0x50);
    assert_eq!(b.step(), 500_000);
    b.cycle(0x5554, 0xF5);
    assert_eq!(b.read(PROTECT), 0);
}

#[test]
fn a_wrong_password_blocks_the_right_one_until_a_reset() {
    let mut b = Bench::new();
    b.dmu.set_password(17, [7; 8]);
    let attempt = |b: &mut Bench, w| {
        b.cycle(0x553C, 17);
        (0..8).for_each(|_| b.cycle(0x553C, w));
        b.read(PROTECT)
    };
    assert_eq!(attempt(&mut b, 1), 0);
    assert_eq!(b.read(ERRSR), PROER);
    assert_eq!(attempt(&mut b, 7), 0);
    b.with(|d, ctx| d.reset(ResetKind::Application, ctx));
    assert_eq!(attempt(&mut b, 7), 2);
}

#[test]
fn an_erase_suspends_serves_a_write_and_resumes() {
    let mut b = Bench::new();
    b.program.load(PF, &[1]).unwrap();
    b.long(PF, 2, 0x80, 0x50);
    b.now = b.now.after(100_000 * US).unwrap();
    b.write(SUSPEND, 1);
    assert_eq!(b.step(), 120);
    assert_eq!((b.read(SUSPEND), b.read(STATUS)), (1 << 16, 0));
    assert!(b.dmu.readable(PF));

    b.write_page(PF + 0x1_0000, false);
    assert_eq!(b.step(), 80);
    b.write_page(PF, false);
    assert_eq!(b.read(ERRSR), SQER);

    b.long(PF, 2, 0x70, 0xCC);
    assert_eq!(b.read(SUSPEND), 0);
    assert_eq!(b.step(), 399_880);
    assert_eq!(b.program_word(PF), 0);
}

#[test]
fn injected_faults_and_interrupts() {
    let mut b = Bench::new();
    b.write(EER, 0x8000_001F);
    b.dmu.inject(FlashFault::ProgramVerify);
    b.dmu.inject(FlashFault::Operation);
    b.write_page(PF, false);
    b.step();
    assert_eq!(b.read(ERRSR), PVER);
    assert_eq!(b.services, [IrqLine(0); 2]);
    b.long(PF, 1, 0x80, 0x50);
    b.step();
    assert_eq!(b.read(ERRSR), PVER | 1);
    let damaged = b.program.read(PF, Width::Word, Access::Read).unwrap_err();
    assert_eq!(damaged.kind, BusErrorKind::DataError);
}

#[test]
fn a_reset_stops_an_erase_and_leaves_the_operation_flag() {
    let mut b = Bench::new();
    b.long(DF, 1, 0x80, 0x50);
    b.with(|d, ctx| d.reset(ResetKind::Application, ctx));
    assert!(b.timers.is_empty());
    assert_eq!((b.read(STATUS), b.read(OPERATION)), (0, 2));
    assert!(b.data.read(DF, Width::Word, Access::Read).is_err());
    b.with(|d, ctx| d.reset(ResetKind::System, ctx));
    assert_eq!(b.read(OPERATION), 0);
}

#[test]
fn a_missing_array_is_an_operation_error() {
    let mut b = Bench::new();
    b.long(0xA030_0000, 1, 0x80, 0x50);
    assert_eq!(b.read(STATUS), 1 << 3);
    b.step();
    assert_eq!((b.read(ERRSR), b.read(STATUS)), (1, 0));
    assert_ne!(ArrayReply::Failed.encode(), ArrayReply::Done.encode());
}

#[test]
fn sleep_makes_all_banks_busy() {
    let mut b = Bench::new();
    b.write(0x64, 3);
    assert_eq!((b.read(0x60), b.read(STATUS)), (1, 0xF));
    b.write(0x64, 0);
    assert_eq!((b.read(0x60), b.read(STATUS)), (0, 0));
    b.write(0x64, 3 << 10);
    assert_eq!(b.read(0x60), 4);
}

/// The flag pattern that iLLD_TC375_ADS_Flash_ECC_Error_Injection expects.
#[test]
fn data_flash_ecc_errors_accumulate_until_cleared() {
    let mut b = Bench::new();
    assert!(!b.dmu.data_error(DataError::Single));
    assert_eq!(b.read(0x44), 0x0081_0081);
    assert!(b.dmu.data_error(DataError::Multiple));
    assert_eq!(b.read(0x44), 0x0089_0088);
    b.write(0x48, 3 << 30 | 3);
    assert_eq!(b.read(0x44), 0);
    assert!(!b.dmu.data_error(DataError::Multiple));
}

#[test]
fn unmodeled_commands_and_registers_stop() {
    let mut b = Bench::new();
    for (addr, group, code) in [
        (PF, 0xA0, 0xAC),
        (0xAF40_0000, 0x80, 0x50),
        (PF, 0x60, 0x14),
    ] {
        b.cycle(0xAA50, addr);
        b.cycle(0xAA58, 1);
        b.cycle(0xAAA8, group);
        let end = b.with(|d, ctx| d.command(0xAAA8, Width::Word, code, ctx));
        assert!(matches!(
            end.unwrap_err().kind,
            BusErrorKind::Unsupported { .. }
        ));
    }
    let kind = |b: &mut Bench, at| b.with(|d, c| d.read(at, Width::Word, c)).unwrap_err().kind;
    assert!(matches!(
        kind(&mut b, 0x2_0010),
        BusErrorKind::Unsupported { .. }
    ));
    assert_eq!(kind(&mut b, 0x1_0200), BusErrorKind::Denied);
}

#[test]
fn a_snapshot_continues_a_running_program() {
    let mut b = Bench::new();
    b.write_page(PF, false);
    let saved = b.dmu.save();
    b.dmu = Dmu::new(TC37X_BANKS, Timing::DATA_SHEET);
    b.dmu.load(&saved).unwrap();
    b.step();
    assert_eq!((b.read(STATUS), b.program_word(PF)), (0, WORD.into()));
}
