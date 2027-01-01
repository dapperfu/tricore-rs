//! The committed ELF files: structure, symbols, and code as the disassembler sees it.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;
use tricore_firmware::elf::{self, Elf};
use tricore_firmware::{ALL, MULTICORE, TC37X, TRAPS};

fn parse(file: &[u8]) -> Elf<'_> {
    Elf::parse(file).unwrap()
}

#[test]
fn every_source_has_its_elf_file_in_the_list() {
    let sources: BTreeSet<String> = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("firmware")
        .read_dir()
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "s"))
        .map(|p| p.file_stem().unwrap().to_str().unwrap().into())
        .collect();
    let listed: BTreeSet<String> = ALL.iter().map(|(name, _)| (*name).into()).collect();
    assert_eq!(sources, listed);
    assert_eq!(listed.len(), ALL.len());
}

#[test]
fn files_are_tricore_executables_with_segments_inside_the_layout() {
    for (name, file) in ALL {
        let elf = parse(file);
        assert_eq!((elf.kind, elf.entry), (elf::ET_EXEC, 0xA000_0000), "{name}");
        assert_eq!(elf.symbol("_start"), Some(elf.entry), "{name}");
        for s in &elf.segments {
            assert_eq!(s.kind, elf::PT_LOAD, "{name}");
            let holds = |addr: u32, len: u32| {
                TC37X
                    .regions
                    .iter()
                    .any(|r| addr >= r.base && addr + len <= r.base + r.size)
            };
            assert!(holds(s.vaddr, s.memsz), "{name} {:08x}", s.vaddr);
            assert!(
                holds(s.paddr, s.data.len() as u32),
                "{name} {:08x}",
                s.paddr
            );
        }
    }
}

/// The address that a `movh.a %aN` / `lea %aN, [%aN]` pair loads.
fn loaded_address(code: &[u8]) -> u32 {
    let word = |at: usize| u32::from_le_bytes(code[at..at + 4].try_into().unwrap());
    let (high, low) = (word(0), word(4));
    assert_eq!((high & 0xFF, low & 0xFF), (0x91, 0xD9));
    let offset = low >> 16 & 0x3F | (low >> 28) << 6 | (low >> 22 & 0x3F) << 10;
    ((high >> 12 & 0xFFFF) << 16).wrapping_add(offset as u16 as i16 as u32)
}

#[test]
fn entry_and_trap_vectors_lead_to_the_named_code() {
    for (name, file) in ALL {
        let elf = parse(file);
        let start = elf.bytes(elf.entry, 10).unwrap();
        assert_eq!(
            Some(loaded_address(start)),
            elf.symbol("start_cpu0"),
            "{name}"
        );
        for class in 0..8 {
            // mov %d14, class takes the first two bytes.
            let entry = elf.bytes(0x8000_0100 + class * 0x20, 12).unwrap();
            assert_eq!(entry[..2], [0x82, (class as u8) << 4 | 0xE], "{name}");
            assert_eq!(
                Some(loaded_address(&entry[2..])),
                elf.symbol("trap_handler"),
                "{name}"
            );
        }
    }
}

#[test]
fn start_code_and_layout_agree_on_the_context_areas() {
    for (name, file) in ALL {
        let elf = parse(file);
        for cpu in 0..3 {
            for end in ["", "_END"] {
                let source = elf.symbol(&format!("CSA{cpu}{end}"));
                assert!(source.is_some(), "{name}");
                assert_eq!(source, elf.symbol(&format!("__CSA{cpu}{end}")), "{name}");
            }
        }
    }
}

#[test]
fn symbols_for_the_acceptance_tests_are_in_ram() {
    let wanted: &[(&str, &[&str])] = &[
        ("blinky", &["blinky_ticks", "led_toggles"]),
        ("blinky_irq", &["led_toggles"]),
        ("button", &["button_level"]),
        ("uart_hello", &["echoed"]),
        ("pwm", &["pwm_period", "pwm_duty"]),
        ("adc_led", &["adc_result", "adc_samples"]),
        (
            "can_loop",
            &["can_rx_id", "can_rx_dlc", "can_rx_data", "can_ok"],
        ),
        (
            "can_pads",
            &["can_rx_id", "can_rx_dlc", "can_rx_data", "can_ok"],
        ),
        ("multicore", &["toggles_cpu0", "core_cpu0"]),
        (
            "traps",
            &["trap_log", "trap_count", "trap_missed", "traps_done"],
        ),
        ("selftest", &["test_result", "test_actual"]),
        (
            "open_drain",
            &["od_cycles", "od_held", "od_read_released", "od_read_low"],
        ),
        ("bench", &["bench_rounds", "bench_result", "bench_done"]),
    ];
    assert_eq!(wanted.len(), ALL.len());
    for (name, symbols) in wanted {
        let elf = parse(ALL.iter().find(|(n, _)| n == name).unwrap().1);
        for symbol in *symbols {
            let at = elf.symbol(symbol);
            assert!(
                at.is_some_and(|a| a >> 16 == 0x7000),
                "{name} {symbol}: {at:x?}"
            );
        }
    }
    let elf = parse(MULTICORE);
    assert_eq!(elf.symbol("toggles_cpu1"), Some(0x6000_0000));
    assert_eq!(elf.symbol("toggles_cpu2"), Some(0x5000_0000));
    assert_eq!(elf.symbol("_start_cpu1"), Some(0xA030_0200));
    assert_eq!(elf.symbol("_start_cpu2"), Some(0xA030_0220));
    assert!(parse(TRAPS).symbol("cause_csu").is_some());
}

/// Needs a TriCore objdump, named by TRICORE_OBJDUMP. Without it there is nothing to check.
#[test]
fn disassembler_shows_resolved_calls() {
    let Some(objdump) = std::env::var_os("TRICORE_OBJDUMP") else {
        return;
    };
    for (name, file) in ALL {
        let elf = parse(file);
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("elf/{name}.elf"));
        let output = Command::new(&objdump).arg("-d").arg(path).output().unwrap();
        assert!(output.status.success(), "{name}");
        let text = String::from_utf8(output.stdout).unwrap();
        let calls: Vec<&str> = text
            .lines()
            .filter_map(|l| l.split_once("\tcall ").map(|(_, target)| target))
            .collect();
        assert!(calls.iter().any(|c| c.ends_with("<main>")), "{name}");
        for call in calls {
            let (address, rest) = call.split_once(' ').unwrap();
            let symbol = rest.trim_matches(['<', '>']);
            let address = u32::from_str_radix(address, 16).unwrap();
            assert_eq!(elf.symbol(symbol), Some(address), "{name}: call {call}");
        }
    }
}
