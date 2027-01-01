//! Every test program against the specification in crates/tricore-firmware/README.md.
mod rig;
use periph_serial::CharacterFormat;
use periph_serial::wire::{UartDecoder, UartEncoder};
use rig::{MS, Rig, US, at, near};
use sim_kernel::Rate;
use sim_mcu::Stop;
use sim_nets::{Drive, Level, Strength};
use tricore_firmware as fw;

/// Checks for edges every `interval`, the first one after `start`, and alternating levels.
fn regular(edges: &[(u64, bool)], start: u64, interval: u64, tolerance: u64) {
    for (n, edge) in edges.iter().enumerate() {
        let found = edge.0;
        let expected = start + (n as u64 + 1) * interval;
        assert!(found.abs_diff(expected) <= tolerance, "{n}: {edges:?}");
        assert_eq!(edge.1, n % 2 == 1);
    }
}

#[test]
fn blinky() {
    let mut rig = Rig::new(fw::BLINKY);
    rig.run_to(2_600 * MS);
    let edges = rig.edges("P00.5");
    // 500 ms in whole ticks per ms of 30 ns each.
    assert_eq!(rig.word("blinky_ticks"), 16_666_500);
    let interval = 16_666_500 * 30_000;
    let (setup, high) = edges[0];
    assert!(high && setup < 100 * US, "{edges:?}");
    assert_eq!(edges.len(), 6, "{edges:?}");
    regular(&edges[1..], setup, interval, 10 * US);
    // No delay accumulates.
    near(edges[5].0 - edges[1].0, 4 * interval, 2 * US);
    assert_eq!(rig.word("led_toggles"), 5);
    rig.no_trap();
}

#[test]
fn blinky_irq() {
    let mut rig = Rig::new(fw::BLINKY_IRQ);
    rig.run_to(2_600 * MS);
    let edges = rig.edges("P00.5");
    assert!(edges[0].1 && edges[0].0 < 450 * US);
    assert_eq!(edges.len(), 6);
    assert!(edges[1].0 > 500 * MS + 450 * US && edges[1].0 < 502 * MS);
    for pair in edges[1..].windows(2) {
        near(pair[1].0 - pair[0].0, 500 * MS, US);
    }
    assert_eq!(rig.word("led_toggles"), 5);
    // WAIT: three seconds cost next to nothing.
    assert!(rig.mcu.instructions(0) < 1_000_000);
    rig.no_trap();
}

#[test]
fn button() {
    let mut rig = Rig::new(fw::BUTTON);
    let mut time = MS;
    rig.run_to(time);
    assert!(rig.high("P00.7") && rig.high("P00.6"));
    assert_eq!(rig.word("button_level"), 1);
    for pressed in [true, false, true] {
        let drive = match pressed {
            true => Drive::strong(false),
            false => Drive::Released,
        };
        rig.mcu.drive("P00.7", drive).unwrap();
        time += 5 * US;
        rig.run_to(time);
        assert_eq!(rig.high("P00.6"), !pressed);
        assert_eq!(rig.word("button_level"), u32::from(!pressed));
    }
    rig.no_trap();
}

/// Decodes the line from the recorded edges.
fn decode(edges: &[(u64, bool)], end: u64) -> Vec<u8> {
    let baud = Rate::hz(115_200).unwrap();
    let mut decoder = UartDecoder::new(baud, CharacterFormat::EIGHT_N_ONE);
    let mut text = Vec::new();
    for &(t, level) in edges {
        text.extend(decoder.edge(at(t), level));
    }
    text.extend(decoder.poll(at(end)));
    assert!(text.iter().all(|c| !c.framing_error && !c.parity_error));
    text.iter().map(|c| c.data as u8).collect()
}

#[test]
fn uart_hello() {
    let mut rig = Rig::new(fw::UART_HELLO);
    rig.mcu.drive("P14.1", Drive::strong(true)).unwrap();
    rig.run_to(4 * MS);
    let edges = rig.edges("P14.0");
    assert_eq!(decode(&edges, 4 * MS), b"Hello TriCore\r\n");
    // `H` is 0x48: start bit and three zeros, then a one.
    let start = edges.iter().position(|e| !e.1).unwrap();
    near(edges[start + 1].0 - edges[start].0, 4 * 8_680_000, 20_000);

    let baud = Rate::hz(115_200).unwrap();
    let mut encoder = UartEncoder::new(baud, CharacterFormat::EIGHT_N_ONE);
    for byte in b"echo!" {
        encoder.send(rig.mcu.now(), u16::from(*byte));
    }
    while let Some(next) = encoder.deadline() {
        rig.run_to(next.as_ps());
        let level = encoder.step(next);
        rig.mcu.drive("P14.1", Drive::strong(level)).unwrap();
    }
    rig.run_to(6 * MS);
    let edges = rig.edges("P14.0");
    assert_eq!(decode(&edges, 6 * MS), b"Hello TriCore\r\necho!");
    assert_eq!(rig.word("echoed"), 5);
    rig.no_trap();
}

#[test]
fn pwm() {
    let mut rig = Rig::new(fw::PWM);
    rig.run_to(12 * MS);
    let edges = rig.edges("P00.5");
    let first = edges.iter().position(|e| e.0 > 2 * MS && e.1).unwrap();
    let edges = &edges[first..];
    assert!(edges.len() > 14, "{edges:?}");
    for cycle in edges.windows(3).step_by(2) {
        near(cycle[1].0 - cycle[0].0, 249_920_000, 1_000);
        near(cycle[2].0 - cycle[0].0, MS, 1_000);
    }
    assert_eq!(rig.word("pwm_period"), 6250);
    assert_eq!(rig.word("pwm_duty"), 1562);
    rig.no_trap();
}

#[test]
fn adc_led() {
    let mut rig = Rig::new(fw::ADC_LED);
    let mut time = 5 * MS;
    let mut samples = 0;
    let cases = [
        (500_000, false, true),
        (1_650_000, false, false),
        (3_000_000, true, false),
        (200_000, false, true),
    ];
    for (microvolts, led1, led2) in cases {
        let drive = Drive::Active {
            level: Level::Analog(microvolts),
            strength: Strength::Strong,
        };
        rig.mcu.drive("AN0", drive).unwrap();
        rig.run_to(time);
        time += MS;
        let expected = microvolts as u64 * 4096 / 3_300_000;
        near(rig.word("adc_result").into(), expected, 2);
        assert_eq!((rig.high("P00.5"), rig.high("P00.6")), (led1, led2));
        assert!(rig.word("adc_samples") > samples);
        samples = rig.word("adc_samples");
    }
    rig.no_trap();
}

fn can_frame_received(rig: &Rig) {
    assert_eq!(rig.word("can_ok"), 1);
    assert_eq!(rig.word("can_rx_id"), 0x777);
    assert_eq!(rig.word("can_rx_dlc"), 8);
    let data = rig.address("can_rx_data");
    assert_eq!(rig.word_at(0, data), 0xC0CA_C01A);
    assert_eq!(rig.word_at(0, data + 4), 0xBA5E_BA11);
    assert!(!rig.high("P00.5"));
    rig.no_trap();
}

#[test]
fn can_loop() {
    let mut rig = Rig::new(fw::CAN_LOOP);
    rig.run_to(3 * MS);
    can_frame_received(&rig);
    for pad in ["P20.8", "P14.0"] {
        assert!(rig.edges(pad).len() < 2, "{pad} moved");
    }
}

/// Runs with both receivers on the wired AND of both transmitters.
#[test]
fn can_pads() {
    let mut rig = Rig::new(fw::CAN_PADS);
    rig.trace.stop_at = vec!["P20.8", "P14.0"];
    let recessive = |rig: &Rig, pad: &str| {
        let net = rig.mcu.pad(pad).unwrap().net;
        net.digital() != Some(sim_nets::Logic::Low)
    };
    loop {
        let bus = recessive(&rig, "P20.8") && recessive(&rig, "P14.0");
        for pad in ["P20.7", "P14.1"] {
            rig.mcu.drive(pad, Drive::strong(bus)).unwrap();
        }
        match rig.mcu.run_until(at(4 * MS), &mut rig.trace) {
            Stop::Requested => {}
            Stop::Limit | Stop::Idle => break,
            other => panic!("{other:X?}"),
        }
    }
    can_frame_received(&rig);
    assert!(!rig.high("P20.6"));
    let sent = rig.edges("P20.8");
    let start = sent.iter().position(|e| !e.1).unwrap();
    for pair in sent[start..].windows(2) {
        let bits = (pair[1].0 - pair[0].0) as f64 / (2 * US) as f64;
        assert!((bits - bits.round()).abs() < 0.02 && bits < 8.5, "{bits}");
    }
    let acknowledge = rig.edges("P14.0");
    let low = acknowledge.iter().position(|e| !e.1).unwrap();
    assert_eq!(acknowledge.len(), low + 2);
    near(acknowledge[low + 1].0 - acknowledge[low].0, 2 * US, US / 20);
}

#[test]
fn can_pads_without_wiring() {
    let mut rig = Rig::new(fw::CAN_PADS);
    rig.run_to(4 * MS);
    assert!(rig.high("P00.5"));
    assert_ne!(rig.word("can_ok"), 1);
}

#[test]
fn multicore() {
    let mut rig = Rig::new(fw::MULTICORE);
    rig.run_to(1_650 * MS);
    for (core, pad, interval, count) in [
        (0, "P00.5", 400, 4),
        (1, "P00.6", 200, 8),
        (2, "P02.0", 100, 16),
    ] {
        let edges = rig.edges(pad);
        assert!(edges[0].1 && edges[0].0 < MS, "{pad}: {edges:?}");
        assert_eq!(edges.len(), count + 1, "{pad}");
        regular(&edges[1..], edges[0].0, interval * MS, 200 * US);
        assert_eq!(rig.word(&format!("core_cpu{core}")), core);
        assert_eq!(rig.word(&format!("toggles_cpu{core}")), count as u32);
    }
    rig.no_trap();
}

#[test]
fn traps() {
    let mut rig = Rig::new(fw::TRAPS);
    rig.run_to(5 * MS);
    assert_eq!(rig.word("traps_done"), 1);
    assert_eq!(rig.word("trap_count"), 12);
    assert_eq!(rig.word("trap_missed"), 0);
    assert!(!rig.high("P00.5"));
    let log = rig.address("trap_log");
    let expected = [
        (1, 7, Some(("cause_grwp", 0))),
        (1, 1, Some(("cause_priv", 0))),
        (2, 4, Some(("cause_aln", 0))),
        (2, 1, Some(("cause_iopc", 0))),
        (5, 1, None),
        (5, 2, None),
        (6, 5, Some(("cause_sys", 4))),
        (4, 2, Some(("cause_dse", 0))),
        (4, 3, None),
        (3, 3, None),
        (3, 2, None),
        (3, 5, None),
    ];
    for (n, (class, tin, cause)) in expected.into_iter().enumerate() {
        let entry = log + 12 * n as u32;
        let found = (rig.word_at(0, entry), rig.word_at(0, entry + 4));
        assert_eq!(found, (class, tin), "entry {}", n + 1);
        if let Some((symbol, offset)) = cause {
            let a11 = rig.word_at(0, entry + 8);
            assert_eq!(a11, rig.address(symbol) + offset, "entry {}", n + 1);
        }
    }
}

#[test]
fn selftest() {
    let mut rig = Rig::new(fw::SELFTEST);
    rig.run_to(5 * MS);
    let (result, actual) = (rig.word("test_result"), rig.word("test_actual"));
    assert_eq!(result, 0, "check {result} gave 0x{actual:X}");
    assert!(!rig.high("P00.5"));
    assert!(rig.edges("P00.5").len() <= 2);
    rig.no_trap();
}

#[test]
fn open_drain() {
    let mut rig = Rig::new(fw::OPEN_DRAIN);
    rig.mcu.drive("P02.1", Drive::resistor(true)).unwrap();
    rig.run_to(10 * MS);
    let edges = rig.edges("P02.1");
    let low = edges.iter().position(|e| !e.1).unwrap();
    assert!(edges.len() > 15);
    for cycle in edges[low..].windows(3).step_by(2) {
        near(cycle[1].0 - cycle[0].0, 500 * US, 3 * US);
        near(cycle[2].0 - cycle[1].0, 510 * US, 3 * US);
    }
    assert_eq!(rig.word("od_read_released"), 1);
    assert_eq!(rig.word("od_read_low"), 0);
    assert_eq!(rig.word("od_held"), 0);
    near(rig.word("od_cycles").into(), 9, 1);

    // Another driver holds the line over the next release.
    let mut time = rig.mcu.now().as_ps();
    while rig.high("P02.1") {
        time += 10 * US;
        rig.run_to(time);
    }
    rig.mcu.drive("P02.1", Drive::strong(false)).unwrap();
    rig.run_to(time + 900 * US);
    assert!(!rig.high("P00.5"));
    assert_eq!(rig.word("od_held"), 1);
    rig.mcu.drive("P02.1", Drive::resistor(true)).unwrap();
    let released = time + 900 * US;
    rig.run_to(released + 490 * US);
    assert!(rig.high("P00.5") && rig.high("P02.1"));
    rig.run_to(released + 510 * US);
    assert!(!rig.high("P02.1"));
    rig.no_trap();
}

#[test]
fn bench() {
    let mut rig = Rig::new(fw::BENCH);
    let (start, end) = (rig.address("bench_start"), rig.address("bench_end"));
    rig.mcu.breakpoints_mut().add(start);
    rig.mcu.breakpoints_mut().add(end);
    let to = |rig: &mut Rig, address: u32| {
        let stop = rig.mcu.run_until(at(1_000 * MS), &mut rig.trace);
        let here = matches!(stop, Stop::Breakpoint { core: 0, pc }
            if rig.mcu.canonical(0, pc) == rig.mcu.canonical(0, address));
        assert!(here, "{stop:X?}");
        rig.mcu.instructions(0)
    };
    let first = to(&mut rig, start);
    // The label is the head of the loop.
    rig.mcu.breakpoints_mut().remove(start);
    let last = to(&mut rig, end);
    assert_eq!(last - first, 3_602_000);
    let time = rig.mcu.now().as_ps() + MS;
    rig.run_to(time);
    assert_eq!(rig.word("bench_rounds"), 2000);
    assert_eq!(rig.word("bench_done"), 1);
    assert_eq!(rig.word("bench_result"), 0x7208_D9AA);
    assert!(!rig.high("P00.5"));
    rig.no_trap();
}
