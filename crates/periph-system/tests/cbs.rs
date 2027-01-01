//! CBS with the access sequences of iLLD. Bit positions are those of IfxCbs_regdef.h.
use periph_system::Cbs;
use sim_kernel::SimTime;
use sim_periph::{Ctx, Peripheral, Requester, ResetKind};
use tricore_memory::{BusErrorKind, MasterId, Width};

const OEC: u32 = 0x78;
const OCNTRL: u32 = 0x7C;
const OSTATE: u32 = 0x80;
const TLS: u32 = 0x70;

fn ctx() -> Ctx {
    let cpu0 = Requester {
        master: MasterId(0),
        supervisor: true,
        endinit_open: false,
        safety_open: false,
    };
    Ctx::with_requester(SimTime::ZERO, cpu0)
}
fn read(c: &mut Cbs, offset: u32) -> u32 {
    c.read(offset, Width::Word, &mut ctx()).unwrap()
}
fn write(c: &mut Cbs, offset: u32, data: u32) {
    c.write(offset, Width::Word, data, &mut ctx()).unwrap();
}

#[test]
fn without_a_debugger_the_debug_system_is_off() {
    assert_eq!(read(&mut Cbs::new(), OSTATE), 0);
}

/// IfxScuWdt_enableWatchdogWithDebugger
#[test]
fn software_enables_the_debug_system() {
    let mut c = Cbs::new();
    for byte in [0xA1, 0x5E, 0xA1] {
        write(&mut c, OEC, byte);
        assert_eq!(read(&mut c, OSTATE) & 1, 0);
    }
    write(&mut c, OEC, 0x5E);
    assert_eq!(read(&mut c, OSTATE) & 1, 1);
    write(&mut c, OCNTRL, 0x3000);
    assert_eq!(read(&mut c, OSTATE), 0x81);
    // WDTSUS changes only together with its protection bit.
    write(&mut c, OCNTRL, 0);
    assert_eq!(read(&mut c, OSTATE), 0x81);
    write(&mut c, OCNTRL, 0x1000);
    assert_eq!(read(&mut c, OSTATE), 1);
    // OEC.DS
    write(&mut c, OEC, 0x100);
    assert_eq!(read(&mut c, OSTATE), 0);
}

#[test]
fn a_wrong_pattern_starts_again() {
    let mut c = Cbs::new();
    for byte in [0xA1, 0x5E, 0x5E, 0xA1, 0x5E] {
        write(&mut c, OEC, byte);
    }
    assert_eq!(read(&mut c, OSTATE), 0);
    for byte in [0xA1, 0x5E] {
        write(&mut c, OEC, byte);
    }
    assert_eq!(read(&mut c, OSTATE), 1);
}

#[test]
fn registers_without_a_model_say_so() {
    let mut c = Cbs::new();
    let read = c.read(TLS, Width::Word, &mut ctx()).unwrap_err();
    assert!(matches!(read.kind, BusErrorKind::Unsupported { .. }));
    // OCNTRL.OC0 with its protection bit.
    let write = c.write(OCNTRL, Width::Word, 3, &mut ctx()).unwrap_err();
    assert!(matches!(write.kind, BusErrorKind::Unsupported { .. }));
}

#[test]
fn state_survives_saving_and_mild_resets() {
    let mut c = Cbs::new();
    for byte in [0xA1, 0x5E, 0xA1] {
        write(&mut c, OEC, byte);
    }
    let mut d = Cbs::new();
    d.load(&c.save()).unwrap();
    write(&mut d, OEC, 0x5E);
    d.reset(ResetKind::System, &mut ctx());
    assert_eq!(read(&mut d, OSTATE), 1);
    d.reset(ResetKind::PowerOn, &mut ctx());
    assert_eq!(read(&mut d, OSTATE), 0);
}
