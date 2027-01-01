//! DMA, flash, resets, boot and modules without a model. The programs are in `programs`.
mod rig;
use rig::{MS, Rig, US, at, device, link, load, near};
use sim_mcu::{Boot, Mcu, McuOptions, Silent, Stop};
use sim_nets::Drive;
use sim_periph::ResetKind;
use tricore_debug::Firmware;
use tricore_firmware as fw;

#[test]
fn dma_copies_memory_and_moves_a_pin() {
    let mut rig = Rig::new(&link(include_bytes!("programs/dma.o")));
    rig.run_to(5 * MS);
    let (source, copy) = (rig.address("source"), rig.address("copy"));
    for n in 0..8 {
        let word = rig.word_at(0, copy + 4 * n);
        assert_eq!(word, rig.word_at(0, source + 4 * n), "word {n}");
    }
    assert_eq!(rig.word_at(0, copy + 28), 0xCAFE);
    // 8192 ticks of 30 ns. The timer matched before its interrupt was enabled, so the first
    // request comes at once.
    let edges = rig.edges("P00.5");
    assert!(edges.len() > 18, "{edges:?}");
    for pair in edges[2..].windows(2) {
        near(pair[1].0 - pair[0].0, 8192 * 30_000, 1_000);
    }
    // CPU0 waits all the time.
    let before = rig.mcu.instructions(0);
    rig.run_to(20 * MS);
    assert_eq!(rig.mcu.instructions(0), before);
    rig.no_trap();
}

#[test]
fn flash_is_erased_and_programmed() {
    let mut rig = Rig::new(&link(include_bytes!("programs/flash.o")));
    rig.mcu.load(0xAF00_1000, &[0x5A; 16]).unwrap();
    rig.mcu.load(0xAF00_2000, &[0xA5; 4]).unwrap();
    rig.run_to(MS / 2);
    assert_eq!(rig.word("before"), 0x5A5A_5A5A);
    assert_eq!(rig.word("busy") & 1, 1);
    assert_eq!(rig.word("done"), 0);
    rig.run_to(1_000 * MS);
    assert_eq!(rig.word("done"), 1);
    assert_eq!(rig.word("erased"), 0);
    let page = rig.address("page");
    assert_eq!(rig.word_at(0, page), 0x1234_5678);
    assert_eq!(rig.word_at(0, page + 4), 0x9ABC_DEF0);
    assert_eq!(rig.word_at(0, 0xAF00_1008), 0x1234_5678);
    assert_eq!(rig.word_at(0, 0xAF00_2000), 0xA5A5_A5A5);
    rig.no_trap();
}

/// RSTSTAT: STBYR and PORST after power-on, SW after a software reset.
#[test]
fn software_reset_restarts_the_program() {
    let mut rig = Rig::new(&link(include_bytes!("programs/reset.o")));
    rig.run_to(10 * MS);
    const SW: u32 = 1 << 4;
    const PORST: u32 = 1 << 16;
    assert_eq!(rig.word_at(0, 0xB000_0000), 0x600D_F00D);
    assert_eq!(rig.word_at(0, 0xB000_0004) & (SW | PORST), PORST);
    assert_eq!(rig.word_at(0, 0xB000_0008) & SW, SW);
    assert_eq!(rig.trace.resets.len(), 2, "{:?}", rig.trace.resets);
    // The program uses the pin only before the reset, which took it back to an input.
    assert!(rig.edges("P00.5").iter().any(|e| !e.1));
    assert!(!rig.mcu.pad("P00.5").unwrap().config.output_enable);
}

#[test]
fn a_low_porst_pin_holds_the_device() {
    let mut rig = Rig::new(fw::BLINKY);
    rig.run_to(MS);
    assert!(rig.high("P00.5"));
    rig.mcu.drive("PORST", Drive::strong(false)).unwrap();
    // The pin has a spike filter.
    rig.run_to(MS + US);
    assert_eq!(rig.trace.resets.len(), 2, "{:?}", rig.trace.resets);
    let reset = rig.trace.resets[1].0.as_ps();
    assert!(reset > MS && reset < MS + US);
    assert!(!rig.mcu.pad("P00.5").unwrap().config.output_enable);
    let held = rig.mcu.instructions(0);
    rig.run_to(700 * MS);
    assert_eq!(rig.mcu.instructions(0), held);
    rig.mcu.drive("PORST", Drive::Released).unwrap();
    rig.run_to(1_250 * MS);
    let edges = rig.edges("P00.5");
    let (last, level) = *edges.last().unwrap();
    assert!(!level);
    near(last, 1_200 * MS, 100 * US);
    assert_eq!(rig.word("led_toggles"), 1);
}

fn boot_header(start: u32) -> Vec<u8> {
    // CRC-32 over the two words, the most significant byte first, as in Ifx_Ssw.h.
    let words = [0xB359_00FE, start];
    let bytes = words.iter().flat_map(|w| w.to_be_bytes());
    let crc = !bytes.fold(!0_u32, |crc, b| {
        (0..8).fold(crc ^ u32::from(b), |c, _| match c & 1 {
            1 => c >> 1 ^ 0xEDB8_8320,
            _ => c >> 1,
        })
    });
    let mut block = vec![0; 0x200];
    for (n, word) in [words[0], words[1], crc, !crc].iter().enumerate() {
        block[4 * n..4 * n + 4].copy_from_slice(&word.to_le_bytes());
    }
    block[0x1F0..0x1F4].copy_from_slice(&0x4321_1234_u32.to_le_bytes());
    block
}

#[test]
fn the_boot_mode_header_gives_the_start_address() {
    let fw = Firmware::parse(fw::SELFTEST).unwrap();
    let mut mcu = Mcu::new(device("TC37x"), McuOptions::default()).unwrap();
    load(&mut mcu, &fw);
    let error = mcu.reset(ResetKind::PowerOn).unwrap_err();
    assert!(error.contains("all are erased"), "{error}");

    let entry = fw.image.entry.unwrap();
    let header = boot_header(entry);
    // A damaged original, then its copy.
    let mut damaged = header.clone();
    damaged[4] ^= 1;
    mcu.load(0xAF40_0000, &damaged).unwrap();
    let error = mcu.reset(ResetKind::PowerOn).unwrap_err();
    assert!(
        error.contains("0xAF400000") && error.contains("CRC"),
        "{error}"
    );
    mcu.load(0xAF40_1000, &header).unwrap();
    mcu.reset(ResetKind::PowerOn).unwrap();
    assert_eq!(mcu.core(0).unwrap().regs().pc, entry);
    assert_eq!(mcu.run_until(at(5 * MS), &mut Silent), Stop::Limit);
    let result = fw.symbols.by_name("test_result").unwrap().address;
    let mut word = [0xFF; 4];
    assert!(mcu.peek(0, result, &mut word));
    assert_eq!(word, [0; 4]);
}

#[test]
fn a_module_without_a_model_stops_the_run_with_its_name() {
    let elf = link(include_bytes!("programs/unmodeled.o"));
    let mut rig = Rig::new(&elf);
    let access = rig.address("access");
    match rig.mcu.run_until(at(MS), &mut Silent) {
        Stop::Unsupported {
            core: Some(0),
            pc,
            what,
        } => {
            assert_eq!(rig.mcu.canonical(0, pc), rig.mcu.canonical(0, access));
            assert!(what.contains("MSC0+0x8"), "{what}");
        }
        other => panic!("{other:?}"),
    }
    let listed = rig.mcu.capabilities();
    assert!(listed.iter().any(|(module, _)| module == "MSC0"));

    let options = McuOptions {
        allow_unsupported: true,
        ..McuOptions::default()
    };
    let mut rig = Rig::with(&elf, options);
    rig.run_to(MS);
    assert_eq!(rig.word("done"), 1);
    assert_eq!(rig.word("result"), 0);
    let counts = rig.mcu.unsupported_counts();
    assert!(
        counts
            .iter()
            .any(|(what, n)| what.contains("MSC0+0x8") && *n == 1)
    );
}

#[test]
fn every_device_and_package_builds() {
    for name in ["TC33x", "TC37x", "TC39x"] {
        let device = device(name);
        let packages = device.packages.iter().map(|p| Some(p.package.clone()));
        for package in packages.chain([None]) {
            let options = McuOptions {
                package,
                ..McuOptions::default()
            };
            let mcu = Mcu::new(device, options).unwrap();
            assert_eq!(mcu.cores(), device.silicon.cpu.len());
            assert!(mcu.pads().any(|p| p == "ESR0"));
        }
    }
    let error = Mcu::new(
        device("TC37x"),
        McuOptions {
            package: Some("none".into()),
            ..McuOptions::default()
        },
    );
    assert!(error.err().unwrap().contains("no package none"));
}
