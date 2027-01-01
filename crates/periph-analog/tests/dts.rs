//! Die temperature sensor with the register accesses of IfxDts_Dts_initModule.
use periph_analog::dts::{DTSLIM, DTSSTAT, Dts, MEASURED, TEMPERATURE};
use sim_kernel::SimTime;
use sim_periph::{Ctx, Effect, Peripheral, ResetKind, Token};
use tricore_memory::Width;

/// Runs one measurement and returns the time of the next.
fn measure(dts: &mut Dts, at: SimTime) -> SimTime {
    let mut ctx = Ctx::new(at);
    dts.event(Token(0), &mut ctx);
    match ctx.effects() {
        [Effect::Service { line }, Effect::Schedule { at, .. }] => {
            assert_eq!(*line, MEASURED);
            *at
        }
        other => panic!("{other:?}"),
    }
}
fn read(dts: &Dts, offset: u32) -> u32 {
    dts.peek(offset, Width::Word).unwrap()
}

#[test]
fn measures_and_checks_limits() {
    let mut dts = Dts::new(25_000_000);
    let mut ctx = Ctx::new(SimTime::from_ps(0));
    dts.reset(ResetKind::PowerOn, &mut ctx);
    let first = SimTime::from_us(2700).unwrap();
    let Effect::Schedule { at, .. } = ctx.effects()[0] else {
        panic!("no measurement");
    };
    assert_eq!(at, first);
    assert_eq!(read(&dts, DTSSTAT), 0);

    // Limits -40 and 127 degrees: 7.505 * 233.15 = 1749.8 and 7.505 * 400.15 = 3003.1.
    for (offset, value) in [(DTSLIM, 1749), (DTSLIM + 2, 3003)] {
        dts.write(offset, Width::Half, value, &mut ctx).unwrap();
    }
    // 7.505 * 298.15 = 2237.6
    let mut next = measure(&mut dts, first);
    assert_eq!(next, SimTime::from_us(5400).unwrap());
    assert_eq!(read(&dts, DTSSTAT), 2237);
    assert_eq!(read(&dts, DTSLIM), 3003 << 16 | 1749);

    // 130 degrees: 7.505 * 403.15 = 3025.6
    dts.analog_input(TEMPERATURE, Some(130_000_000), &mut ctx);
    next = measure(&mut dts, next);
    assert_eq!(read(&dts, DTSSTAT), 3025);
    assert_eq!(read(&dts, DTSLIM), 1 << 31 | 3003 << 16 | 1749);
    dts.analog_input(TEMPERATURE, Some(-50_000_000), &mut ctx);
    measure(&mut dts, next);
    assert_eq!(read(&dts, DTSLIM), 1 << 31 | 3003 << 16 | 1 << 15 | 1749);
    dts.write(DTSLIM, Width::Word, 3003 << 16 | 1749, &mut ctx)
        .unwrap();
    assert_eq!(read(&dts, DTSLIM), 3003 << 16 | 1749);
    assert!(dts.write(DTSSTAT, Width::Word, 0, &mut ctx).is_err());
}
