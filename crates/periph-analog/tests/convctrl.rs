//! CONVCTRL with the accesses of the EVADC examples and of the iLLD Convctrl driver.
use periph_analog::Convctrl;
use sim_kernel::SimTime;
use sim_periph::{Ctx, Peripheral, Requester, ResetKind};
use tricore_memory::{BusErrorKind, MasterId, Width};

const CLC: u32 = 0x00;
const OCS: u32 = 0x28;
const KRSTCLR: u32 = 0x2C;
const KRST1: u32 = 0x30;
const KRST0: u32 = 0x34;
const ACCEN0: u32 = 0x3C;
const CCCTRL: u32 = 0x7C;
const PHSCFG: u32 = 0x80;
const PHSSFTY: u32 = 0x84;

/// ENDINIT set, as in code outside the protected sections.
const CLOSED: Requester = Requester {
    endinit_open: false,
    safety_open: false,
    ..Requester::OPEN
};
/// ENDINIT of the CPU clear, the safety ENDINIT set.
const CPU_ENDINIT: Requester = Requester {
    endinit_open: true,
    ..CLOSED
};

fn write(c: &mut Convctrl, who: Requester, offset: u32, data: u32) -> Result<(), BusErrorKind> {
    let mut ctx = Ctx::with_requester(SimTime::from_ps(0), who);
    c.write(offset, Width::Word, data, &mut ctx)
        .map_err(|e| e.kind)
}
fn read(c: &mut Convctrl, offset: u32) -> Result<u32, BusErrorKind> {
    c.read(offset, Width::Word, &mut Ctx::new(SimTime::from_ps(0)))
        .map_err(|e| e.kind)
}

/// init_CONVCTRL of BMETAL_TC377_ADS_EVADC_Daisy_Chain_1.
fn example() -> Convctrl {
    let mut c = Convctrl::new();
    assert_eq!(read(&mut c, CLC), Ok(3));
    write(&mut c, CPU_ENDINIT, CLC, 0).unwrap();
    assert_eq!(read(&mut c, CLC), Ok(0));
    write(&mut c, CPU_ENDINIT, CCCTRL, 0xB000_0000).unwrap();
    write(&mut c, CPU_ENDINIT, PHSCFG, 0x0000_8003).unwrap();
    write(&mut c, CPU_ENDINIT, CCCTRL, 0).unwrap();
    c
}

#[test]
fn example_sequence() {
    let mut c = example();
    // PDWC is a write control and reads 0.
    assert_eq!(read(&mut c, PHSCFG), Ok(3));
    assert_eq!(read(&mut c, CCCTRL), Ok(0));
}

/// IfxConvctrl_initializeModule writes PHSCFG after it has set ENDINIT again.
#[test]
fn driver_sequence() {
    let mut c = Convctrl::new();
    write(&mut c, CPU_ENDINIT, CLC, 0).unwrap();
    write(&mut c, CPU_ENDINIT, CCCTRL, 0xB << 28).unwrap();
    let old = read(&mut c, PHSCFG).unwrap();
    write(&mut c, CLOSED, PHSCFG, old & !0xF | 1 << 15 | 5).unwrap();
    write(&mut c, CPU_ENDINIT, CCCTRL, 0).unwrap();
    assert_eq!(read(&mut c, PHSCFG), Ok(5));
}

#[test]
fn divider_needs_the_lock_open_and_its_write_control() {
    let mut c = example();
    for tc in [0, 0xA, 0xF] {
        write(&mut c, CPU_ENDINIT, CCCTRL, tc << 28).unwrap();
        assert_eq!(
            write(&mut c, CLOSED, PHSCFG, 0x8007),
            Err(BusErrorKind::Denied)
        );
    }
    write(&mut c, CPU_ENDINIT, CCCTRL, 0xB << 28).unwrap();
    write(&mut c, CLOSED, PHSCFG, 7).unwrap();
    assert_eq!(read(&mut c, PHSCFG), Ok(3));
}

#[test]
fn protection() {
    let mut c = example();
    for offset in [CLC, KRST0, KRST1, KRSTCLR, CCCTRL, ACCEN0] {
        assert_eq!(
            write(&mut c, CLOSED, offset, 0),
            Err(BusErrorKind::Denied),
            "{offset:#x}"
        );
    }
    assert_eq!(
        write(&mut c, CPU_ENDINIT, ACCEN0, 0),
        Err(BusErrorKind::Denied)
    );
    write(&mut c, Requester::OPEN, ACCEN0, 1 << 2).unwrap();
    assert_eq!(
        write(&mut c, Requester::OPEN, CCCTRL, 0),
        Err(BusErrorKind::Denied)
    );
    let dma = Requester {
        master: MasterId(2),
        ..Requester::OPEN
    };
    write(&mut c, dma, CCCTRL, 0).unwrap();
}

#[test]
fn disabled_absent_and_unmodeled() {
    let mut c = Convctrl::new();
    for offset in [CCCTRL, PHSCFG, PHSSFTY, 0x04, 0x38, 0x88, 0xFC] {
        assert_eq!(
            read(&mut c, offset),
            Err(BusErrorKind::Denied),
            "{offset:#x}"
        );
    }
    write(&mut c, CPU_ENDINIT, CLC, 0).unwrap();
    assert!(matches!(
        read(&mut c, 0x08),
        Err(BusErrorKind::Unsupported { .. })
    ));
    // IfxConvctrl_clearAlarmFlag, then the two injections of the driver.
    write(&mut c, CLOSED, PHSSFTY, 1 << 16).unwrap();
    assert_eq!(read(&mut c, PHSSFTY), Ok(0));
    for injection in [1 << 20, 1 << 21] {
        let result = write(&mut c, CLOSED, PHSSFTY, injection);
        assert!(matches!(result, Err(BusErrorKind::Unsupported { .. })));
    }
}

/// IfxConvctrl_resetModule.
#[test]
fn kernel_reset_and_application_reset() {
    let mut c = example();
    write(&mut c, CPU_ENDINIT, KRST1, 1).unwrap();
    assert_eq!(read(&mut c, PHSCFG), Ok(3), "one request is not enough");
    write(&mut c, CPU_ENDINIT, KRST0, 1).unwrap();
    assert_eq!(read(&mut c, KRST0), Ok(2));
    write(&mut c, CPU_ENDINIT, KRSTCLR, 1).unwrap();
    assert_eq!(read(&mut c, KRST0), Ok(0));
    assert_eq!((read(&mut c, PHSCFG), read(&mut c, CLC)), (Ok(0), Ok(0)));
    c.reset(ResetKind::Application, &mut Ctx::new(SimTime::from_ps(0)));
    assert_eq!(read(&mut c, CLC), Ok(3));
}

#[test]
fn suspend_state_and_saved_state() {
    let mut c = example();
    let mut ctx = Ctx::new(SimTime::from_ps(0));
    write(&mut c, CLOSED, OCS, 2 << 24).unwrap();
    assert_eq!(read(&mut c, OCS), Ok(0), "SUS needs SUS_P");
    write(&mut c, CLOSED, OCS, 1 << 28 | 2 << 24).unwrap();
    c.freeze(true, &mut ctx);
    assert_eq!(read(&mut c, OCS), Ok(1 << 29 | 2 << 24));
    let mut copy = Convctrl::new();
    copy.load(&c.save()).unwrap();
    assert_eq!(copy, c);
    assert!(copy.load(&[]).is_err());
}
