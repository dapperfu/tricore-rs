//! Programs on the other devices of the family.
mod rig;
use rig::{MS, Rig, US, link, near};
use sim_mcu::McuOptions;
use sim_nets::{Drive, Level, Strength};
use tricore_firmware as fw;

/// The TC39x has the memories, modules and pins that the programs for the TC37x use, at the same
/// addresses (IfxCpu_reg.h, IfxPort_PinMap of both devices), so it must do the same.
#[test]
fn a_tc39x_runs_the_programs_of_a_tc37x() {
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
    for (name, elf) in programs {
        let run = |device| {
            let mut rig = Rig::on(device, elf, McuOptions::default());
            rig.run_to(15 * MS);
            let counts: Vec<_> = (0..3).map(|n| rig.mcu.instructions(n)).collect();
            (rig.trace, counts)
        };
        let (small, large) = (run("TC37x"), run("TC39x"));
        assert!(small.1[0] > 1_000, "{name}");
        assert_eq!(small, large, "{name}");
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
