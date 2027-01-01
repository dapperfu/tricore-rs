//! External requests, traps, emergency stop, reset pins and idle mode.
mod common;
use common::*;
use periph_system::signal::{scu_sink, scu_source};
use periph_system::{Device, scu_port};
use sim_nets::{Drive, Logic};
use sim_periph::{Effect, IrqLine, Port, ResetKind};

const TRAPSTAT: u32 = 0x124;
const EICR0: u32 = 0x210;
const EIFR: u32 = 0x220;
const FMR: u32 = 0x224;
const PDRR: u32 = 0x228;
const IGCR0: u32 = 0x22C;

fn open() -> Board {
    Board::new(Device::tc37x())
}
fn pin(b: &mut Board, name: &str, high: bool) {
    b.call(Scu, |p, ctx| {
        let port = p.port(name).unwrap();
        p.input(port, Logic::from_bool(high), ctx);
    });
}
fn pulse(source: u16) -> [(u16, bool); 2] {
    [(source, true), (source, false)]
}

#[test]
fn names_resolve() {
    let mut b = open();
    b.call(Scu, |p, _| {
        assert_eq!(p.port("REQ0A"), Some(Port(0)));
        assert_eq!(p.port("REQ7C"), Some(Port(58)));
        assert_eq!(p.port("REQ8A"), None);
        assert_eq!(p.port("EMGSTOPB"), Some(scu_port::EMGSTOPB));
        assert_eq!(p.irq_line("ERU3"), Some(IrqLine(3)));
        assert_eq!(p.irq_line("ERU4"), None);
    });
}

/// The iLLD example `ERU_Interrupt_1_KIT_TC375_LK`: REQ3A at P10.3, falling edge, output 0.
#[test]
fn falling_edge_gives_an_interrupt() {
    let mut b = open();
    // Channel 3 is the upper half of EICR1: EXIS 0, FEN, LDEN off, EIEN, INP 0
    b.field(Scu, EICR0 + 4, 24, 1, 1);
    b.field(Scu, EICR0 + 4, 27, 1, 1);
    // Output 0: always active
    b.field(Scu, IGCR0, 14, 2, 1);
    pin(&mut b, "REQ3A", true);
    pin(&mut b, "REQ3B", true);
    pin(&mut b, "REQ3B", false);
    assert!(b.services(Scu).is_empty());
    pin(&mut b, "REQ3A", false);
    assert_eq!(b.services(Scu), [0]);
    assert_eq!(b.triggers(Scu), pulse(scu_source::ERU_IOUT));
    assert_eq!(b.rd(Scu, EIFR), 1 << 3);
    b.wr(Scu, FMR, 1 << (16 + 3));
    assert_eq!(b.rd(Scu, EIFR), 0);
}

#[test]
fn outputs_four_to_seven_share_the_interrupts() {
    let mut b = open();
    // Channel 0, input C, rising edge to output 6
    b.wr(Scu, EICR0, 2 << 4 | 1 << 9 | 1 << 11 | 6 << 12);
    b.wr(Scu, IGCR0 + 12, 1 << 14);
    pin(&mut b, "REQ0C", true);
    assert_eq!(b.services(Scu), [2]);
    assert_eq!(b.triggers(Scu), pulse(scu_source::ERU_IOUT + 6));
}

#[test]
fn pattern_detection_gates_and_triggers() {
    let mut b = open();
    // Output 1 waits for the flags of channels 0 and 2 and reacts to a change of the pattern.
    b.wr(Scu, IGCR0, (0b101 | 1 << 13 | 2 << 14) << 16);
    b.wr(Scu, FMR, 1);
    assert_eq!(b.rd(Scu, PDRR), 0);
    assert!(b.triggers(Scu).is_empty());
    b.wr(Scu, FMR, 1 << 2);
    assert_eq!(b.rd(Scu, PDRR), 2);
    let mut expected = vec![(scu_source::ERU_PDOUT + 1, true)];
    expected.extend(pulse(scu_source::ERU_IOUT + 1));
    assert_eq!(b.triggers(Scu), expected);
    assert_eq!(b.services(Scu), [1]);
    // The pattern is gone, so the gate is closed.
    b.wr(Scu, FMR, 1 << 16);
    assert_eq!(b.triggers(Scu), [(scu_source::ERU_PDOUT + 1, false)]);
    assert!(b.services(Scu).is_empty());
}

#[test]
fn level_detection_follows_the_pin() {
    let mut b = open();
    b.wr(Scu, EICR0, 1 << 9 | 1 << 10);
    pin(&mut b, "REQ0A", true);
    assert_eq!(b.rd(Scu, EIFR), 1);
    pin(&mut b, "REQ0A", false);
    assert_eq!(b.rd(Scu, EIFR), 0);
}

#[test]
fn traps_reach_enabled_cpus_only() {
    let mut b = open();
    b.wr(Scu, 0x128, 1 << 2);
    assert!(b.triggers(Scu).is_empty(), "all disabled after reset");
    // Enabling with a flag set requests the trap.
    b.wr(Scu, 0x130, !(1 << 10));
    assert_eq!(b.triggers(Scu), [(scu_source::NMI + 1, true)]);
    b.wr(Scu, 0x12C, 1 << 2);
    assert_eq!(b.triggers(Scu), [(scu_source::NMI + 1, false)]);
    assert_eq!(b.rd(Scu, TRAPSTAT), 0);
    // The SMU request, enabled on CPU0
    b.wr(Scu, 0x130, !(1 << 3));
    b.call(Scu, |p, ctx| p.trigger(scu_sink::SMU_NMI, true, ctx));
    assert_eq!(b.rd(Scu, TRAPSTAT), 8);
    assert_eq!(b.triggers(Scu), [(scu_source::NMI, true)]);
}

#[test]
fn emergency_stop_latches_in_synchronous_mode() {
    let mut b = open();
    // Port B, active low, enabled
    pin(&mut b, "EMGSTOPB", true);
    b.wr(Scu, 0xFC, 1 | 1 << 2 | 1 << 3);
    assert!(b.triggers(Scu).is_empty());
    pin(&mut b, "EMGSTOPA", false);
    assert!(b.triggers(Scu).is_empty());
    pin(&mut b, "EMGSTOPB", false);
    let [on, off] = pulse(scu_source::ALARM_EMERGENCY_STOP);
    assert_eq!(
        b.triggers(Scu),
        [on, off, (scu_source::EMERGENCY_STOP, true)]
    );
    pin(&mut b, "EMGSTOPB", true);
    assert!(b.triggers(Scu).is_empty());
    b.wr(Scu, 0x100, 2 << 24);
    assert_eq!(b.triggers(Scu), [(scu_source::EMERGENCY_STOP, false)]);
}

#[test]
fn reset_requests_follow_rstcon() {
    let mut b = open();
    // RSTCON after reset: ESR0, SMU and software give an application reset, ESR1 and STM none.
    pin(&mut b, "ESR0", true);
    pin(&mut b, "ESR1", true);
    assert!(b.resets().is_empty());
    pin(&mut b, "ESR1", false);
    let stm1 = scu_sink::STM_RESET + 1;
    b.call(Scu, |p, ctx| p.trigger(stm1, true, ctx));
    assert!(b.resets().is_empty());
    pin(&mut b, "ESR0", false);
    assert_eq!(b.resets(), [ResetKind::Application]);
    b.reset(ResetKind::Application);
    assert_eq!(b.rd(Scu, RSTSTAT) & 0xFFFF, 1);
    b.wr(Scu, RSTCON, 1 << 12);
    b.call(Scu, |p, ctx| p.trigger(stm1, true, ctx));
    assert_eq!(b.resets(), [ResetKind::System]);
    b.reset(ResetKind::System);
    assert_eq!(b.rd(Scu, RSTSTAT) & 0xFFFF, 1 << 6);
}

#[test]
fn esr_pins_can_be_outputs() {
    let mut b = open();
    b.wr(Scu, 0xA0, 0b1000 << 12 | 0b1100 << 4);
    b.log.clear();
    b.wr(Scu, 0xA8, 0b11);
    b.wr(Scu, 0xA8, 0b11 << 16);
    let drives: Vec<_> = b
        .log
        .iter()
        .filter_map(|(_, e)| match e {
            Effect::Output { port, drive } => Some((*port, *drive)),
            _ => None,
        })
        .collect();
    let expected = [
        (scu_port::ESR0, Drive::Released),
        (scu_port::ESR1, Drive::strong(true)),
        (scu_port::ESR0, Drive::strong(false)),
        (scu_port::ESR1, Drive::strong(false)),
    ];
    assert_eq!(drives, expected);
}

/// SCU_IN, and the emergency stop in its direct mode.
#[test]
fn pin_levels_last_through_a_reset() {
    let mut b = open();
    pin(&mut b, "ESR0", true);
    pin(&mut b, "ESR1", true);
    for kind in [
        ResetKind::Application,
        ResetKind::System,
        ResetKind::PowerOn,
    ] {
        b.reset(kind);
        assert_eq!(b.rd(Scu, 0xAC), 0b11, "{kind:?}");
    }
}

/// `IfxCpu_setCoreMode` for the own CPU, and the wake-up by an interrupt
#[test]
fn idle_request_and_wake_up() {
    let mut b = open();
    b.cpu = 1;
    b.clear_endinit(wdtcpu(1), 0x3C);
    assert_eq!(b.rd(Scu, 0xCC), 0x100, "normal mode");
    b.field(Scu, 0xCC, 0, 2, 1);
    assert_eq!(b.triggers(Scu), [(scu_source::IDLE + 1, true)]);
    assert_eq!(b.rd(Scu, 0xCC), 0x301, "idle mode");
    b.call(Scu, |p, ctx| p.trigger(scu_sink::WAKE + 1, true, ctx));
    assert_eq!(b.rd(Scu, 0xCC), 0x100);
}

/// SCU_Die_Temp_Sensor_1_KIT_TC375_LK prints at each request.
#[test]
fn each_temperature_measurement_requests_service() {
    let mut b = open();
    let line = b.call(Pms, |p, _| p.irq_line("DTS"));
    assert_eq!(line, Some(IrqLine(0)));
    b.advance(us(2_699));
    assert!(b.services(Pms).is_empty());
    // A warm reset does not restart the measurement.
    b.reset(ResetKind::Application);
    b.advance(us(1));
    assert_eq!(b.services(Pms), [0]);
    b.advance(us(5_400));
    assert_eq!(b.services(Pms), [0, 0]);
}
