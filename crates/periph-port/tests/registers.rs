//! Register map, reset values and protection, against the tables of the user's manuals.
use periph_port::{Controller, Family, PortDef, PortModule, sink};
use sim_kernel::SimTime;
use sim_nets::{Drive, Logic};
use sim_periph::{Ctx, Effect, Peripheral, Port, Requester, ResetKind};
use tricore_memory::{BusErrorKind, MasterId, Width};

const OUT: u32 = 0x00;
const OMR: u32 = 0x04;
const ID: u32 = 0x08;
const IOCR0: u32 = 0x10;
const IN: u32 = 0x24;
const PDR0: u32 = 0x40;
const PDR1: u32 = 0x44;
const ESR: u32 = 0x50;
const PDISC: u32 = 0x60;
const PCSR: u32 = 0x64;
const OMSR0: u32 = 0x70;
const OMCR0: u32 = 0x80;
const OMSR: u32 = 0x90;
const OMCR: u32 = 0x94;
const LPCR0: u32 = 0xA0;
const ACCEN1: u32 = 0xF8;
const ACCEN0: u32 = 0xFC;

fn module(family: Family, number: u8) -> PortModule {
    PortModule::new(PortDef::new(family, number, 0xFFFF).unwrap())
}
fn p33() -> PortModule {
    module(Family::Tc37x, 33)
}
fn write_as(
    m: &mut PortModule,
    by: Requester,
    offset: u32,
    width: Width,
    data: u32,
) -> Result<Vec<Effect>, BusErrorKind> {
    let mut ctx = Ctx::with_requester(SimTime::ZERO, by);
    m.write(offset, width, data, &mut ctx).map_err(|e| e.kind)?;
    Ok(ctx.into_effects())
}
fn write(m: &mut PortModule, offset: u32, data: u32) -> Vec<Effect> {
    write_as(m, Requester::OPEN, offset, Width::Word, data).unwrap()
}
fn read(m: &PortModule, offset: u32) -> Option<u32> {
    m.peek(offset, Width::Word)
}

/// Tables 67 to 83 of the TC37x manual: each port has the group registers of its width.
#[test]
fn the_width_of_a_port_decides_about_its_registers() {
    // Port, number of IOCR, OMSR and OMCR groups, number of PDR registers.
    let table = [
        (0, 4, 2),
        (1, 2, 1),
        (2, 3, 2),
        (10, 3, 2),
        (11, 4, 2),
        (12, 1, 1),
        (13, 1, 1),
        (14, 3, 2),
        (15, 3, 2),
        (20, 4, 2),
        (21, 2, 1),
        (22, 3, 2),
        (23, 2, 1),
        (32, 2, 1),
        (33, 4, 2),
        (34, 2, 1),
        (40, 4, 2),
    ];
    assert!(Family::Tc37x.ports().eq(table.iter().map(|t| t.0)));
    for (number, groups, halves) in table {
        let m = module(Family::Tc37x, number);
        for base in [IOCR0, OMSR0, OMCR0] {
            let count = (0..4).filter(|i| read(&m, base + 4 * i).is_some()).count();
            assert_eq!(count, groups, "P{number} 0x{base:X}");
        }
        let count = [PDR0, PDR1].iter().filter(|o| read(&m, **o).is_some());
        assert_eq!(count.count(), halves, "P{number}");
        for reserved in [
            0x0C, 0x20, 0x28, 0x3C, 0x48, 0x54, 0x68, 0x98, 0xC0, 0xF4, 0x100,
        ] {
            assert_eq!(read(&m, reserved), None, "P{number} 0x{reserved:X}");
        }
    }
    assert_eq!(PortDef::new(Family::Tc33x, 1, 0xFFFF), None);
    assert_eq!(PortDef::new(Family::Tc36x, 34, 0xFFFF), None);
}

#[test]
fn reset_values() {
    let zero = [OUT, OMR, IN, ESR, OMSR, OMCR, OMSR0, OMCR0, ACCEN1];
    let check = |family, number, list: &[(u32, u32)]| {
        let m = module(family, number);
        for (offset, want) in list {
            assert_eq!(read(&m, *offset), Some(*want), "P{number} 0x{offset:X}");
        }
        for offset in zero {
            assert_eq!(read(&m, offset), Some(0), "P{number} 0x{offset:X}");
        }
        assert_eq!(read(&m, ACCEN0), Some(0xFFFF_FFFF));
        assert_eq!(read(&m, ID).map(|v| v >> 8), Some(0xC8C0));
    };
    let tc37x = Family::Tc37x;
    let pull = 0x1010_1010;
    check(
        tc37x,
        0,
        &[
            (IOCR0, pull),
            (0x1C, pull),
            (PDR1, 0x2222_2222),
            (PDISC, 0),
            (PCSR, 0),
        ],
    );
    // P33.8 stays in tri-state, and its PCSR bit is set.
    check(
        tc37x,
        33,
        &[
            (0x14, pull),
            (0x18, 0x1010_1000),
            (PDR0, 0x2222_2222),
            (PCSR, 0x100),
        ],
    );
    check(tc37x, 2, &[(PDR1, 0x2222)]);
    check(
        tc37x,
        40,
        &[
            (IOCR0, 0),
            (0x1C, 0),
            (PDR0, 0),
            (PDR1, 0),
            (PDISC, 0xFFFF),
            (PCSR, 0),
        ],
    );
    check(
        tc37x,
        13,
        &[(PDR0, 0x2222), (LPCR0, 0x5480), (LPCR0 + 4, 0x5480)],
    );
    check(tc37x, 14, &[(LPCR0 + 20, 0xC0)]);
    check(
        tc37x,
        21,
        &[(LPCR0, 0xC0), (LPCR0 + 4, 0xC0), (LPCR0 + 8, 0x5480)],
    );
    check(Family::Tc33x, 21, &[(LPCR0 + 8, 0x80)]);
    check(Family::Tc39x, 15, &[(LPCR0 + 24, 0x5480)]);
    check(Family::Tc36x, 21, &[(LPCR0 + 4, 0xC0), (LPCR0 + 8, 0x5480)]);
    check(Family::Tc38x, 13, &[(LPCR0 + 12, 0x5480)]);
    assert_eq!(read(&module(Family::Tc36x, 21), LPCR0), None);
    assert_eq!(read(&module(Family::Tc36x, 22), LPCR0), None);
    assert_eq!(read(&module(Family::Tc38x, 15), LPCR0 + 24), None);
    assert_eq!(read(&module(tc37x, 13), LPCR0 + 8), None);
    assert_eq!(read(&module(tc37x, 0), LPCR0), None);
}

/// The startup software leaves pins without a ball disabled, and skips a PDR without any ball.
#[test]
fn a_small_package_changes_the_startup_values() {
    let m = PortModule::new(PortDef::new(Family::Tc37x, 33, 0x00F0).unwrap());
    assert_eq!(read(&m, PDISC), Some(0xFF0F));
    assert_eq!(read(&m, PDR0), Some(0x2222_2222));
    assert_eq!(read(&m, PDR1), Some(0));
}

#[test]
fn tristate_request_is_taken_over_by_the_next_reset() {
    let mut m = p33();
    let mut ctx = Ctx::new(SimTime::ZERO);
    m.trigger(sink::TRISTATE, true, &mut ctx);
    assert_eq!(read(&m, IOCR0), Some(0x1010_1010));
    m.reset(ResetKind::Module, &mut ctx);
    assert_eq!(read(&m, IOCR0), Some(0x1010_1010));
    write(&mut m, OUT, 0xFFFF);
    write(&mut m, ESR, 1);
    for kind in [
        ResetKind::Application,
        ResetKind::System,
        ResetKind::PowerOn,
    ] {
        m.reset(kind, &mut ctx);
        assert_eq!(read(&m, IOCR0), Some(0));
        assert_eq!((read(&m, OUT), read(&m, ESR)), (Some(0), Some(0)));
    }
}

/// Bits that a write of all ones leaves set.
#[test]
fn write_masks() {
    let tc37x = Family::Tc37x;
    let table = [
        (tc37x, 33, IOCR0, 0xF8F8_F8F8),
        (tc37x, 12, IOCR0, 0xF8F8_F8F8),
        (tc37x, 33, OUT, 0xFFFF),
        (tc37x, 2, OUT, 0x0FFF),
        (tc37x, 12, PDR0, 0xFFFF),
        (tc37x, 2, PDR1, 0xFFFF),
        (tc37x, 33, PDR1, 0xFFFF_FFFF),
        (tc37x, 33, ESR, 0xFEFF),
        (tc37x, 21, ESR, 0x00FB),
        (tc37x, 40, ESR, 0),
        (tc37x, 12, PDISC, 0x000F),
        (tc37x, 0, PCSR, 0x0C00),
        (tc37x, 11, PCSR, 0x005F),
        (tc37x, 33, PCSR, 0xFFFF),
        (tc37x, 34, PCSR, 0x0002),
        (tc37x, 40, PCSR, 0x1C2E),
        (tc37x, 2, PCSR, 0),
        (Family::Tc39x, 40, PCSR, 0x9C2E),
        (Family::Tc36x, 11, PCSR, 0x005F),
        (Family::Tc36x, 33, PCSR, 0x3FFF),
        (Family::Tc36x, 40, PCSR, 0x002E),
        (Family::Tc38x, 33, PCSR, 0xFFFF),
        (Family::Tc38x, 34, PCSR, 0x0002),
        (Family::Tc38x, 40, PCSR, 0x9C2E),
        (Family::Tc38x, 41, PCSR, 0),
        (Family::Tc33x, 11, PCSR, 0),
        (tc37x, 13, LPCR0, 0xFF80),
        (tc37x, 14, LPCR0 + 20, 0x00FF),
        (Family::Tc33x, 21, LPCR0 + 8, 0x0080),
        (tc37x, 33, ACCEN1, 0),
        (tc37x, 33, ACCEN0, 0xFFFF_FFFF),
    ];
    for (family, number, offset, want) in table {
        let mut m = module(family, number);
        write(&mut m, offset, 0xFFFF_FFFF);
        assert_eq!(read(&m, offset), Some(want), "P{number} 0x{offset:X}");
    }
}

/// The access mode column: who may write which register.
#[test]
fn protection() {
    let user = Requester {
        supervisor: false,
        ..Requester::OPEN
    };
    let closed = Requester {
        endinit_open: false,
        ..Requester::OPEN
    };
    let unsafe_ = Requester {
        safety_open: false,
        ..Requester::OPEN
    };
    // Offset, then whether user mode, closed ENDINIT, closed safety ENDINIT, and a master that
    // ACCEN0 locks out may write.
    let table = [
        (OUT, [true, true, true, false]),
        (OMR, [true, true, true, false]),
        (IOCR0, [true, true, true, false]),
        (OMSR0, [true, true, true, false]),
        (OMCR0, [true, true, true, false]),
        (OMSR, [true, true, true, false]),
        (OMCR, [true, true, true, false]),
        (PDR0, [false, false, true, false]),
        (ESR, [false, false, true, false]),
        (PDISC, [false, false, true, false]),
        (LPCR0, [false, false, true, false]),
        (PCSR, [false, true, false, true]),
        (ACCEN1, [false, true, false, true]),
        (ACCEN0, [false, true, false, true]),
        (ID, [false; 4]),
        (IN, [false; 4]),
    ];
    for (offset, allowed) in table {
        for (who, allowed) in [user, closed, unsafe_].into_iter().zip(allowed) {
            let mut m = module(Family::Tc37x, 13);
            let before = read(&m, offset);
            let result = write_as(&mut m, who, offset, Width::Word, 0);
            assert_eq!(result.is_ok(), allowed, "0x{offset:X} {who:?}");
            if !allowed {
                assert_eq!(result, Err(BusErrorKind::Denied));
                assert_eq!(read(&m, offset), before);
            }
        }
        let mut m = module(Family::Tc37x, 13);
        write(&mut m, ACCEN0, !(1 << 5));
        let locked = Requester {
            master: MasterId(5),
            ..Requester::OPEN
        };
        let result = write_as(&mut m, locked, offset, Width::Word, 0);
        assert_eq!(result.is_ok(), allowed[3], "0x{offset:X} master 5");
    }
    // ACCEN1 enables no master.
    for id in [32, 63, 255] {
        let by = Requester {
            master: MasterId(id),
            ..Requester::OPEN
        };
        assert!(write_as(&mut p33(), by, OUT, Width::Word, 1).is_err());
    }
}

#[test]
fn narrow_accesses() {
    let mut m = p33();
    let open = Requester::OPEN;
    // One byte of IOCR8 configures P33.9 alone.
    write_as(&mut m, open, 0x19, Width::Byte, 0x80).unwrap();
    assert_eq!(read(&m, 0x18), Some(0x1010_8000));
    assert_eq!(m.peek(0x1A, Width::Half), Some(0x1010));
    // A narrow write to OMR is padded with zeros: the upper half only clears.
    write(&mut m, OUT, 0x0201);
    write_as(&mut m, open, OMR + 2, Width::Half, 0x0200).unwrap();
    assert_eq!(read(&m, OUT), Some(0x0001));
    for (offset, width) in [
        (0x01, Width::Half),
        (0x02, Width::Word),
        (0x00, Width::Double),
    ] {
        assert!(write_as(&mut m, open, offset, width, 0).is_err());
        assert_eq!(m.peek(offset, width), None);
    }
}

#[test]
fn output_modification() {
    let mut m = p33();
    let mut step = |offset, data, want| {
        write(&mut m, offset, data);
        assert_eq!(read(&m, OUT), Some(want), "0x{offset:X} = 0x{data:X}");
        // The modification registers read as 0.
        let back = if offset == OUT { want } else { 0 };
        assert_eq!(read(&m, offset), Some(back));
    };
    step(OUT, 0x00F0, 0x00F0);
    step(OMR, 0x0000_0001, 0x00F1);
    step(OMR, 0x0010_0000, 0x00E1);
    // Both bits toggle: pin 1 goes up, pin 5 goes down.
    step(OMR, 0x0022_0022, 0x00C3);
    step(OMSR, 0x8000, 0x80C3);
    step(OMCR, 0x8000_0000, 0x00C3);
    // The group forms ignore bits of other pins.
    step(OMSR0 + 8, 0xFFFF, 0x0FC3);
    step(OMCR0 + 4, 0xFFFF_0000, 0x0F03);
    step(OMCR0 + 8, 0x0100_FFFF, 0x0E03);
}

/// Only the pins that change produce an output effect.
#[test]
fn output_effects_follow_the_changed_bits() {
    let mut m = p33();
    m.reset(ResetKind::PowerOn, &mut Ctx::new(SimTime::ZERO));
    let output = |pin, high| Effect::Output {
        port: Port(pin),
        drive: Drive::strong(high),
    };
    assert_eq!(
        write(&mut m, OMSR, 0x0202),
        [output(1, true), output(9, true)]
    );
    assert!(write(&mut m, OMSR, 0x0202).is_empty());
    assert_eq!(write(&mut m, OMR, 0x0200_0000), [output(9, false)]);
}

#[test]
fn in_shows_the_last_defined_level() {
    let mut m = p33();
    let mut ctx = Ctx::new(SimTime::ZERO);
    let mut level = |m: &mut PortModule, l| m.input(Port(9), l, &mut ctx);
    level(&mut m, Logic::High);
    assert_eq!(read(&m, IN), Some(0x0200));
    level(&mut m, Logic::HighZ);
    level(&mut m, Logic::Unknown);
    assert_eq!(read(&m, IN), Some(0x0200));
    level(&mut m, Logic::Low);
    assert_eq!(read(&m, IN), Some(0));
    assert!(ctx.effects().is_empty());
}

#[test]
fn a_module_without_a_model_is_reported() {
    let unsupported = |effects: Vec<Effect>| {
        effects
            .iter()
            .any(|e| matches!(e, Effect::Unsupported { .. }))
    };
    // Ethernet, standby controller, HSCT.
    assert!(unsupported(write(&mut module(Family::Tc37x, 11), PCSR, 1)));
    assert!(unsupported(write(&mut p33(), PCSR, 0x0101)));
    assert!(unsupported(write(
        &mut module(Family::Tc37x, 21),
        LPCR0,
        0xC3
    )));
    // The SMU bit is set from reset, and the EVADC bits wait for the EVADC.
    assert!(!unsupported(write(&mut p33(), PCSR, 0x0100)));
    assert!(!unsupported(write(
        &mut module(Family::Tc37x, 0),
        PCSR,
        0x0C00
    )));
    let def = PortDef::new(Family::Tc37x, 33, 0xFFFF).unwrap();
    assert!(def.controllers.contains(&(Controller::Smu, 0x0100)));
}

#[test]
fn names() {
    let m = module(Family::Tc37x, 12);
    assert_eq!(m.port("3"), Some(Port(3)));
    for name in ["4", "03", "", "x"] {
        assert_eq!(m.port(name), None);
    }
    assert_eq!(p33().port("15"), Some(Port(15)));
    assert_eq!(m.irq_line("0"), None);
}

#[test]
fn a_saved_state_continues_identically() {
    let mut m = p33();
    write(&mut m, IOCR0, 0x8080_8080);
    write(&mut m, OUT, 0x1234);
    let bytes = m.save();
    let mut back = p33();
    back.load(&bytes).unwrap();
    assert_eq!(back.save(), bytes);
    assert_eq!(write(&mut back, IOCR0, 0x10), write(&mut m, IOCR0, 0x10));
    assert!(module(Family::Tc37x, 13).load(&bytes).is_err());
    assert!(back.load(&[1, 2]).is_err());
}
