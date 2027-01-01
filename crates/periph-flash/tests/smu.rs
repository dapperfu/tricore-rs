//! Replays the SMU code examples of iLLD and checks the reactions by hand calculation.
use periph_flash::smu::{Smu, SmuState, TC37X_ALARMS, alarm, smu_source};
use sim_kernel::SimTime;
use sim_nets::{Drive, Logic};
use sim_periph::{Ctx, Effect, IrqLine, Peripheral, Requester, ResetKind, Token};
use tricore_memory::{BusErrorKind, Width};

const CMD: u32 = 0x20;
const STS: u32 = 0x24;
const FSP: u32 = 0x28;
const AGC: u32 = 0x2C;
const RTC: u32 = 0x30;
const KEYS: u32 = 0x34;
const DBG: u32 = 0x38;
const PCTL: u32 = 0x3C;
const AEX: u32 = 0x70;
const AG10: u32 = 0x1C0 + 40;
/// Software alarm 0 is ALM10[0].
const SOFTWARE_ALARM: u32 = 6;
const MS: u64 = 1_000_000_000;

struct Bench {
    smu: Smu,
    now: SimTime,
}

impl Bench {
    fn new() -> Self {
        let mut b = Bench {
            smu: Smu::new(TC37X_ALARMS),
            now: SimTime::ZERO,
        };
        b.with(|s, ctx| s.reset(ResetKind::PowerOn, ctx));
        b
    }
    fn with(&mut self, f: impl FnOnce(&mut Smu, &mut Ctx)) -> Vec<Effect> {
        let mut ctx = Ctx::new(self.now);
        f(&mut self.smu, &mut ctx);
        ctx.into_effects()
    }
    fn write(&mut self, at: u32, v: u32) -> Vec<Effect> {
        self.with(|s, ctx| s.write(at, Width::Word, v, ctx).unwrap())
    }
    fn read(&mut self, at: u32) -> u32 {
        let mut ctx = Ctx::new(self.now);
        self.smu.read(at, Width::Word, &mut ctx).unwrap()
    }
    fn alarm(&mut self, group: u16, index: u16) -> Vec<Effect> {
        self.with(|s, ctx| s.trigger(alarm(group, index), true, ctx))
    }
    /// IfxSmu_setAlarmAction.
    fn action(&mut self, group: u32, index: u32, action: u32) {
        self.write(KEYS, 0xBC);
        for i in 0..3 {
            let at = 0x100 + group * 12 + i * 4;
            let old = self.read(at) & !(1 << index);
            self.write(at, old | (action >> i & 1) << index);
        }
        self.write(KEYS, 0);
    }
    fn result(&mut self) -> u32 {
        self.read(STS) >> 8 & 1
    }
}

fn service(line: u16) -> Effect {
    Effect::Service {
        line: IrqLine(line),
    }
}
fn signal(source: u16, level: bool) -> Effect {
    Effect::Trigger { source, level }
}
fn pulse(source: u16) -> [Effect; 2] {
    [signal(source, true), signal(source, false)]
}

/// SMU_Fault_Signaling_1_KIT_TC375_LK, with the pin looped back.
#[test]
fn the_fault_signal_follows_the_example() {
    let mut b = Bench::new();
    b.write(KEYS, 0xBC);
    b.write(AGC, 1 << 29);
    // PRE1 = 7 gives 2.56 us. 2 ms need TFSP_HIGH = 0, which is 41.9 ms.
    b.write(FSP, 7);
    b.write(0x190 + 40, 1);
    let pin = b.smu.port("FSP0").unwrap();
    let status = b.smu.port("FSP_STS0").unwrap();
    let drive = |high| {
        vec![Effect::Output {
            port: pin,
            drive: Drive::strong(high),
        }]
    };
    assert_eq!(b.write(PCTL, 0x85), drive(false));
    b.with(|s, ctx| s.input(status, Logic::Low, ctx));
    b.write(KEYS, 0);
    assert_eq!(b.read(STS) >> 10 & 1, 0);

    assert_eq!(b.write(CMD, 2), drive(true));
    b.with(|s, ctx| s.input(status, Logic::High, ctx));
    assert_eq!(b.read(STS) >> 10 & 1, 1);
    assert_eq!(b.write(CMD, 0), [signal(smu_source::RUN, true)]);
    assert_eq!((b.read(DBG), b.result()), (1, 0));

    let fault = b.write(CMD, SOFTWARE_ALARM);
    assert!(fault.contains(&drive(false)[0]));
    assert_eq!((b.smu.state(), b.read(AG10) & 1), (SmuState::Fault, 1));

    b.write(CMD, 5);
    b.write(AG10, 1);
    assert_eq!(b.read(AG10) & 1, 0);

    // 16384 periods of 2.56 us are 41.94304 ms.
    b.now = SimTime::from_ps(41 * MS);
    // An earlier command is accepted, logged and executed then.
    let at = SimTime::from_ps(41_943_040_000);
    let token = Token(2);
    assert_eq!(b.write(CMD, 2), [Effect::Schedule { at, token }]);
    assert_eq!((b.result(), b.smu.state()), (0, SmuState::Fault));
    b.now = at;
    let released = b.with(|s, ctx| s.event(token, ctx));
    assert!(released.contains(&drive(true)[0]));
    assert_eq!((b.result(), b.smu.state()), (0, SmuState::Run));
}

#[test]
fn a_reset_drops_a_logged_release() {
    let mut b = Bench::new();
    b.write(KEYS, 0xBC);
    b.write(AGC, 1 << 29);
    b.write(0x190 + 40, 1);
    b.write(CMD, 2);
    b.write(CMD, 0);
    b.write(CMD, SOFTWARE_ALARM);
    b.write(CMD, 2);
    let token = Token(2);
    let reset = b.with(|s, ctx| s.reset(ResetKind::Application, ctx));
    assert!(reset.contains(&Effect::Cancel { token }));
    assert!(b.with(|s, ctx| s.event(token, ctx)).is_empty());
}

/// SMU_IR_Alarm_1_KIT_TC375_LK.
#[test]
fn a_software_alarm_requests_an_interrupt_once() {
    let mut b = Bench::new();
    b.write(KEYS, 0xBC);
    b.write(AGC, 1);
    b.action(10, 0, 2);
    b.write(CMD, 0);
    assert_eq!(b.write(CMD, SOFTWARE_ALARM), [service(0)]);
    assert_eq!((b.read(AG10), b.read(AEX)), (1, 1));
    assert_eq!(b.write(CMD, SOFTWARE_ALARM), []);

    b.write(CMD, 5);
    b.write(AG10, 1);
    assert_eq!(b.write(CMD, SOFTWARE_ALARM), [service(0)]);
    assert_eq!(b.read(AEX), 0x1_0001);
    b.write(0x74, 0x1_0001);
    assert_eq!(b.read(AEX), 0);
}

/// SMU_Reset_Alarm_1 and the other reactions.
#[test]
fn reset_nmi_and_emergency_stop_go_to_the_scu() {
    let mut b = Bench::new();
    b.write(KEYS, 0xBC);
    // IGCS1 requests SR1 and SR2. IGCS1 and NMI also stop the ports.
    b.write(AGC, 6 << 4 | 2 << 24 | 8 << 24);
    b.action(10, 0, 6);
    b.action(10, 1, 5);
    b.action(0, 4, 3);
    b.write(CMD, 0);
    assert_eq!(b.write(CMD, SOFTWARE_ALARM), pulse(smu_source::RESET));
    let stop = pulse(smu_source::EMERGENCY_STOP);
    let nmi = b.write(CMD, SOFTWARE_ALARM | 1 << 4);
    assert_eq!(nmi, [pulse(smu_source::NMI), stop.clone()].concat());
    let irq = b.alarm(0, 4);
    assert_eq!(irq, [vec![service(1), service(2)], stop.to_vec()].concat());
    assert_eq!(b.read(AEX), 1 << 10 | 1 << 9 | 1 << 11 | 1 << 27 | 6);
    assert_eq!(b.write(CMD, 3), pulse(smu_source::EMERGENCY_STOP));
}

/// Watchdog_1_KIT_TC375_LK never starts the SMU, and its README says that the device resets when
/// the program does not serve the watchdog. CF0 and CF2 of group 8 are set after a reset (TC37x
/// appendix), which is the NMI, and the time-out of a recovery timer requests the reset.
#[test]
fn a_watchdog_alarm_resets_the_device_by_default() {
    for index in [10, 11, 12, 16] {
        let mut b = Bench::new();
        let first = b.alarm(8, index);
        assert!(first.ends_with(&pulse(smu_source::NMI)), "{first:?}");
        let timer = first.iter().find_map(|e| match e {
            Effect::Schedule { token, .. } => Some(*token),
            _ => None,
        });
        let timer = timer.expect("a recovery timer runs");
        let late = b.with(|s, ctx| s.event(timer, ctx));
        assert!(late.contains(&signal(smu_source::RESET, true)), "{late:?}");
    }
    // Other alarms wait for the RUN state.
    let mut b = Bench::new();
    b.action(8, 5, 6);
    assert_eq!(b.alarm(8, 5), []);
}

#[test]
fn start_state_writes_set_alarms_and_missing_alarms_stay_0() {
    let mut b = Bench::new();
    b.write(AG10, 0x80_0001);
    assert_eq!(b.read(AG10), 1);
    b.write(CMD, SOFTWARE_ALARM);
    assert_eq!(b.result(), 1);
    b.write(CMD, 0);
    b.write(AG10, 2);
    assert_eq!(b.read(AG10), 1);
    b.write(CMD, 0);
    assert_eq!(b.result(), 1);
    assert_eq!(b.alarm(3, 0), []);
    assert_eq!(b.read(0x1C0 + 12), 0);
}

#[test]
fn keys_lock_the_configuration() {
    let mut b = Bench::new();
    b.write(AGC, 7);
    assert_eq!(b.read(AGC), 0);
    b.write(KEYS, 0xBC);
    b.write(AGC, 7);
    assert_eq!(b.read(AGC), 7);
    b.write(KEYS, 0xFF00);
    b.write(KEYS, 0xBC);
    b.write(AGC, 1);
    assert_eq!((b.read(KEYS), b.read(AGC)), (0xFF00, 7));

    let closed = Requester {
        safety_open: false,
        ..Requester::OPEN
    };
    let mut ctx = Ctx::with_requester(b.now, closed);
    let e = b.smu.write(AGC, Width::Word, 0, &mut ctx).unwrap_err();
    assert_eq!(e.kind, BusErrorKind::Denied);
}

#[test]
fn a_recovery_timer_that_is_not_stopped_raises_its_alarm() {
    let mut b = Bench::new();
    b.write(KEYS, 0xBC);
    b.write(AGC, 1);
    // ALM10[0] for timer 0, 1000 periods of 20 ns.
    b.write(0x60, 10);
    b.write(RTC, 1000 << 8 | 1);
    b.action(10, 0, 2);
    // Release the fault that the pin shows after power-on.
    b.write(CMD, 2);
    b.write(CMD, 0);
    let start = Effect::Schedule {
        at: SimTime::from_ps(20_000_000),
        token: Token(0),
    };
    assert_eq!(b.write(CMD, SOFTWARE_ALARM), [start.clone(), service(0)]);
    assert_eq!(b.read(STS) >> 16, 1);
    b.write(CMD, SOFTWARE_ALARM);
    assert_eq!(b.read(STS) >> 16, 3);
    b.write(CMD, 4);
    assert_eq!((b.result(), b.read(STS) >> 16), (0, 2));
    b.write(CMD, 4);
    assert_eq!(b.result(), 1);

    b.write(CMD, 5);
    b.write(AG10, 1);
    b.write(CMD, SOFTWARE_ALARM);
    let late = b.with(|s, ctx| s.event(Token(0), ctx));
    // ALM10[16] resets and signals the fault by default.
    assert!(late.contains(&signal(smu_source::RESET, true)));
    assert_eq!(b.smu.state(), SmuState::Fault);
    assert_eq!(b.read(AG10), 1 | 1 << 16 | 1 << 18);
    // Alarms: two from software, the timer and the FSP. One fault.
    assert_eq!(b.read(0x40), 4 << 4 | 1);
}

/// The loop of SafetyKit_SSW_05_SMU_REG_MONITOR_TEST.
#[test]
fn the_register_monitor_test_ends_and_raises_its_alarms() {
    let mut b = Bench::new();
    b.write(KEYS, 0xBC);
    for bit in 0..11 {
        b.write(0x300, 1 << bit);
        assert_eq!(b.read(0x308) >> bit & 1, 1);
        b.write(0x300, 0);
    }
    assert_eq!(b.read(0x304), 0);
    // ALM6[3] is the EMEM, which the TC37x does not have.
    assert_eq!(b.read(0x1C0 + 24), 0x0380_01F7);
    assert_eq!(b.read(AG10), 3 << 20);
    b.write(0x308, 0);
    assert_eq!(b.read(0x308), 0);
}

#[test]
fn an_application_reset_keeps_the_pin_and_records_the_alarms() {
    let mut b = Bench::new();
    b.write(KEYS, 0xBC);
    b.write(PCTL, 0x85);
    b.write(CMD, 2);
    b.write(CMD, 0);
    b.write(CMD, SOFTWARE_ALARM);
    let saved = b.smu.save();
    let reset = b.with(|s, ctx| s.reset(ResetKind::Application, ctx));
    assert_eq!(reset, [signal(smu_source::RUN, false)]);
    assert_eq!((b.read(AG10), b.read(0x200 + 40)), (0, 1));
    assert_eq!((b.read(DBG), b.read(PCTL)), (0, 0x85));
    b.smu.load(&saved).unwrap();
    assert_eq!((b.smu.state(), b.read(AG10)), (SmuState::Run, 1));
}

#[test]
fn the_alive_test_and_unmodeled_protocols() {
    let mut b = Bench::new();
    assert_eq!(
        b.write(CMD, 7 | 5 << 4),
        [signal(smu_source::ALIVE_TEST, true)]
    );
    assert_eq!(
        b.write(CMD, 7 | 10 << 4),
        [signal(smu_source::ALIVE_TEST, false)]
    );
    b.write(KEYS, 0xBC);
    let mut ctx = Ctx::new(b.now);
    let e = b.smu.write(FSP, Width::Word, 1 << 5, &mut ctx).unwrap_err();
    assert!(matches!(e.kind, BusErrorKind::Unsupported { .. }));
}
