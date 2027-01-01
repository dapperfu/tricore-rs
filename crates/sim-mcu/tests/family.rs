//! Programs on the other devices of the family.
mod rig;
use rig::{MS, Rig, US, link, near};
use sim_mcu::McuOptions;
use sim_nets::{Drive, Level, Strength};
use tricore_firmware::{self as fw, Layout, Region};

/// Every program does the same on `name` as on a TC37x, down to the time of each edge.
fn same_as_tc37x(name: &str, programs: &[(&str, &[u8])]) {
    for (program, elf) in programs {
        let run = |device| {
            let mut rig = Rig::on(device, elf, McuOptions::default());
            rig.run_to(15 * MS);
            let cpus = sim_definition::device(name).unwrap().silicon.cpu.len();
            let counts: Vec<_> = (0..cpus.min(3)).map(|n| rig.mcu.instructions(n)).collect();
            (rig.trace, counts)
        };
        let (reference, other) = (run("TC37x"), run(name));
        assert!(reference.1[0] > 1_000, "{program}");
        assert_eq!(reference, other, "{program} on {name}");
    }
}

/// The TC38x and the TC39x have the memories, modules and pins that the programs for the TC37x
/// use, at the same addresses (IfxCpu_reg.h, IfxPort_PinMap of the devices), so they must do the
/// same.
#[test]
fn larger_devices_run_the_programs_of_a_tc37x() {
    let timers = link(include_bytes!("programs/timers.o"));
    let programs: [(&str, &[u8]); 9] = [
        ("blinky_irq", fw::BLINKY_IRQ),
        ("uart_hello", fw::UART_HELLO),
        ("pwm", fw::PWM),
        ("adc_led", fw::ADC_LED),
        ("can_loop", fw::CAN_LOOP),
        ("multicore", fw::MULTICORE),
        ("selftest", fw::SELFTEST),
        ("traps", fw::TRAPS),
        ("timers", &timers),
    ];
    same_as_tc37x("TC38x", &programs);
    same_as_tc37x("TC39x", &programs);
}

/// The layout of the test firmware within a TC36x: 2 MB for each flash bank, and 192 KB instead of
/// 240 KB of data memory. All of it also exists in a TC37x.
fn small_layout() -> Layout {
    let regions = fw::TC37X.regions.iter().map(|region| {
        let (base, size) = match region.name {
            "flash0" | "flash1" => (region.base, region.size - 0x10_0000),
            "vectors_cpu0" | "vectors_cpu1" | "vectors_cpu2" => {
                (region.base - 0x10_0000, region.size)
            }
            "dspr0" | "dspr1" => (region.base, region.size - 0x1_0000),
            _ => (region.base, region.size),
        };
        Region {
            base,
            size,
            ..*region
        }
    });
    let stacks = fw::TC37X.symbols.iter().map(|&(name, address)| {
        let smaller = address >= 0x6000_0000;
        (name, if smaller { address - 0x1_0000 } else { address })
    });
    Layout {
        regions: Vec::leak(regions.collect()),
        symbols: Vec::leak(stacks.collect()),
        ..fw::TC37X
    }
}

/// Both devices run the same file, which `programs/make.sh` assembles for the TC36x. Two programs
/// stay out: `multicore` needs CPU2, and `timers` needs TOM2.
#[test]
fn a_tc36x_runs_the_programs_of_a_tc37x() {
    let objects: [(&str, &[u8]); 7] = [
        ("blinky_irq", include_bytes!("programs/tc36x/blinky_irq.o")),
        ("uart_hello", include_bytes!("programs/tc36x/uart_hello.o")),
        ("pwm", include_bytes!("programs/tc36x/pwm.o")),
        ("adc_led", include_bytes!("programs/tc36x/adc_led.o")),
        ("can_loop", include_bytes!("programs/tc36x/can_loop.o")),
        ("selftest", include_bytes!("programs/tc36x/selftest.o")),
        ("traps", include_bytes!("programs/tc36x/traps.o")),
    ];
    let layout = small_layout();
    for (name, object) in objects {
        let elf = fw::link(object, &layout).expect("a program that fits");
        same_as_tc37x("TC36x", &[(name, &elf)]);
    }
}

/// The expected times are in the head of the program. TOUT14 and its TOM output, the addresses and
/// the service request number are those of the TC33x appendix.
#[test]
fn a_tc33x_runs_its_timers_and_converter() {
    let elf = link(include_bytes!("programs/tc33x.o"));
    let mut rig = Rig::on("TC33x", &elf, McuOptions::default());
    let drive = Drive::Active {
        level: Level::Analog(1_100_000),
        strength: Strength::Strong,
    };
    rig.mcu.drive("AN0", drive).unwrap();
    rig.run_to(20 * MS);
    assert_eq!(rig.trace.traps, []);
    assert_eq!(rig.trace.resets.len(), 1, "{:?}", rig.trace.resets);

    let steps = |pad: &str| -> Vec<(u64, bool)> {
        let edges = rig.edges(pad);
        let steps = edges.windows(2).map(|e| (e[1].0 - e[0].0, e[0].1));
        steps.skip(2).collect()
    };
    let (stm, t12, tom) = (steps("P00.6"), steps("P02.0"), steps("P00.5"));
    assert!(stm.len() > 20 && t12.len() > 300 && tom.len() > 30);
    for (time, _) in stm {
        near(time, 65_536 * 10_000, US);
    }
    for (time, high) in t12 {
        near(time, if high { 25 * US } else { 75 * US }, 20_000);
    }
    for (time, high) in tom {
        near(time, if high { 250 * US } else { 750 * US }, 200_000);
    }
    near((rig.word("result") & 0xFFFF).into(), 1365, 2);
}
