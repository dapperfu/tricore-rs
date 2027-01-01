use sim_kernel::SimTime;
use sim_nets::{Condition, Drive, Fault, Level, Logic, NetValue, Rails, Strength, Thresholds};
use sim_pads::{
    BankId, DriveReason, DriverMode, Fabric, FabricUpdate, InputDef, InputId, InputLevel,
    InputSelect, InputSource, Lvds, OutputSource, PadBank, PadConfig, PadDef, PadElectrical,
    PadError, PadEvent, PadId, PadKind, Pull, Selector, SignalId, UnresolvedPolicy,
};
use std::collections::BTreeMap;

const T0: SimTime = SimTime::ZERO;
const L: Drive = Drive::strong(false);
const H: Drive = Drive::strong(true);
const Z: Drive = Drive::Released;
const GPIO: SignalId = SignalId(0);
const PWM: SignalId = SignalId(1);
const STIM: DriveReason = DriveReason::Stimulus;

fn t(ps: u64) -> SimTime {
    SimTime(ps)
}

/// A 3.3 V supply with limits at 0.40 and 0.57 of it, and at 0.35 and 0.67 with hysteresis.
fn electrical() -> PadElectrical {
    PadElectrical {
        levels: BTreeMap::from([(
            0,
            InputLevel {
                thresholds: Thresholds::new(1_320_000, 1_881_000).unwrap(),
                hysteresis: Thresholds::new(1_155_000, 2_211_000).unwrap(),
                pull_up_max: 80,
                pull_down_max: 105,
            },
        )]),
        lvds: None,
        rails: Rails {
            low: 0,
            high: 3_300_000,
        },
        analog: true,
        filter: 0,
        input_delay: 0,
        output_delay: 0,
        unresolved: UnresolvedPolicy::Unknown,
        disabled_level: Logic::Unknown,
    }
}

fn source(signal: SignalId, needs_enable: bool) -> OutputSource {
    OutputSource {
        signal,
        needs_enable,
        complement: false,
    }
}

fn pad(name: &str, kind: PadKind) -> PadDef {
    PadDef {
        name: name.into(),
        kind,
        domain: "VEXT".into(),
        electrical: electrical(),
        reset: PadConfig::default(),
        sources: BTreeMap::from([(0, source(GPIO, true)), (1, source(PWM, true))]),
        fault_drive: false,
    }
}

/// One device with one pad.
struct Rig {
    f: Fabric,
    b: BankId,
    p: PadId,
}
impl Rig {
    fn new(def: PadDef, delays: bool) -> Self {
        let mut bank = PadBank::new(delays);
        let p = bank.add_pad(def).unwrap();
        let mut f = Fabric::new();
        let (b, _) = f.add_bank(T0, "mcu", bank).unwrap();
        Rig { f, b, p }
    }
    fn plain() -> Self {
        Self::new(pad("PA0", PadKind::Drivable), false)
    }
    fn cfg(&mut self, now: u64, c: PadConfig) -> FabricUpdate {
        self.f.configure(t(now), self.b, self.p, c).unwrap()
    }
    fn sig(&mut self, now: u64, s: SignalId, d: Drive) -> FabricUpdate {
        self.f.set_signal(t(now), self.b, s, d).unwrap()
    }
    fn ext(&mut self, now: u64, d: Drive) -> FabricUpdate {
        self.f.stimulate(t(now), self.b, self.p, d, STIM).unwrap()
    }
    fn wake(&mut self, now: u64) -> FabricUpdate {
        self.f.wake(t(now), self.b, self.p).unwrap()
    }
    fn net(&self) -> NetValue {
        let n = self.f.nets().net_id("mcu.PA0").unwrap();
        self.f.nets().net_state(n).unwrap().value
    }
    fn level(&self) -> Logic {
        self.f.bank(self.b).unwrap().level(self.p).unwrap()
    }
    fn analog(&self) -> Option<i64> {
        self.f.bank(self.b).unwrap().status(self.p).unwrap().analog
    }
}
fn dig(l: Logic) -> NetValue {
    NetValue::Digital(l)
}
fn wakes(u: &FabricUpdate) -> Vec<u64> {
    u.pads
        .iter()
        .filter_map(|(_, e)| match e {
            PadEvent::Wake { at, .. } => Some(at.0),
            _ => None,
        })
        .collect()
}
const OUT: PadConfig = PadConfig {
    select: 0,
    invert: false,
    output_enable: true,
    input_enable: false,
    mode: DriverMode::PushPull,
    pull_enable: false,
    pull: Pull::Down,
    hysteresis: false,
    input_level: 0,
    lvds: Lvds::Off,
    analog_enable: false,
    safe_mode_output: false,
    drive_strength: 0,
    slew: 0,
};
const INOUT: PadConfig = PadConfig {
    input_enable: true,
    ..OUT
};
const IN: PadConfig = PadConfig {
    output_enable: false,
    ..INOUT
};

/// Reference: e200-rs requirements PAD-006, PAD-009, PAD-012, PAD-015, PAD-016
/// Reference: e200-rs requirements PAD-010.
#[test]
fn driver_truth_table() {
    use DriverMode::{HighZ, OpenDrain, PushPull};
    use Logic::{High, Low, Unknown};
    let x = Drive::Active {
        level: Level::Unknown,
        strength: Strength::Strong,
    };
    // mode, output enable, pull, invert, signal -> net
    let table = [
        (PushPull, true, None, false, L, Low),
        (PushPull, true, None, false, H, High),
        (PushPull, true, None, true, H, Low),
        (PushPull, true, None, true, L, High),
        (PushPull, true, None, false, Z, Logic::HighZ),
        (PushPull, true, None, true, Z, Logic::HighZ),
        (PushPull, true, None, false, x, Unknown),
        (PushPull, true, Some(Pull::Up), false, L, Low),
        (PushPull, true, Some(Pull::Up), false, Z, High),
        (PushPull, false, None, false, H, Logic::HighZ),
        (PushPull, false, Some(Pull::Down), false, H, Low),
        (PushPull, false, Some(Pull::Up), false, L, High),
        (OpenDrain, true, None, false, L, Low),
        (OpenDrain, true, None, false, H, Logic::HighZ),
        (OpenDrain, true, Some(Pull::Up), false, H, High),
        (OpenDrain, true, None, true, H, Low),
        (OpenDrain, true, None, true, L, Logic::HighZ),
        (OpenDrain, true, None, false, x, Unknown),
        (OpenDrain, false, None, false, L, Logic::HighZ),
        (HighZ, true, None, false, H, Logic::HighZ),
        (HighZ, true, Some(Pull::Down), false, H, Low),
    ];
    for (mode, output_enable, pull, invert, signal, want) in table {
        let mut r = Rig::plain();
        r.sig(0, GPIO, signal);
        r.cfg(
            0,
            PadConfig {
                mode,
                output_enable,
                invert,
                pull_enable: pull.is_some(),
                pull: pull.unwrap_or_default(),
                ..OUT
            },
        );
        assert_eq!(
            r.net(),
            dig(want),
            "{mode:?} {output_enable} {pull:?} {invert} {signal:?}"
        );
    }
}

/// Reference: e200-rs requirements PAD-012 and PAD-013: output, then resistor on the board, then pull inside the pad.
#[test]
fn a_resistor_wins_against_the_pull_of_the_pad_and_loses_against_its_output() {
    for (high, pull) in [(true, Pull::Down), (false, Pull::Up)] {
        let mut r = Rig::plain();
        let pulled = PadConfig {
            pull_enable: true,
            pull,
            ..IN
        };
        r.cfg(0, pulled);
        assert_eq!(r.level(), if high { Logic::Low } else { Logic::High });
        r.ext(1, Drive::resistor(high));
        assert_eq!(r.level(), if high { Logic::High } else { Logic::Low });
        r.sig(2, GPIO, Drive::strong(!high));
        r.cfg(
            2,
            PadConfig {
                output_enable: true,
                ..pulled
            },
        );
        assert_eq!(r.level(), if high { Logic::Low } else { Logic::High });
    }
}

/// Reference: e200-rs requirements PAD-007, PAD-008, PAD-014, PAD-018, PAD-030
/// Reference: e200-rs requirements PAD-022.
#[test]
fn readback_shows_the_pin_not_the_register() {
    let mut r = Rig::plain();
    r.sig(0, GPIO, H);
    let u = r.cfg(1, INOUT);
    assert_eq!(r.level(), Logic::High);
    // Both buffers came on together, so no unresolved input may be reported.
    assert!(
        !u.pads
            .iter()
            .any(|(_, e)| matches!(e, PadEvent::Unresolved { .. }))
    );
    let u = r.ext(2, L);
    assert_eq!(r.level(), Logic::Unknown);
    assert_eq!(u.reports[0].condition, Some(Condition::Contention));
    assert_eq!(u.reports[0].drivers.len(), 2);
    let unresolved = PadEvent::Unresolved {
        pad: r.p,
        value: dig(Logic::Unknown),
    };
    assert!(u.pads.contains(&(r.b, unresolved)));
    r.ext(3, Z);
    assert_eq!(r.level(), Logic::High);
    // A call in the past changes nothing.
    assert!(r.f.set_signal(t(2), r.b, GPIO, L).is_err());
    let status = r.f.bank(r.b).unwrap().status(r.p).unwrap();
    assert_eq!(status.source_drive, H);
    // Without the input buffer nothing is read back.
    r.cfg(4, OUT);
    assert_eq!(r.level(), Logic::Unknown);
    assert_eq!(r.net(), dig(Logic::High));
}

/// Reference: e200-rs requirements PAD-017
#[test]
fn unresolved_policies() {
    use Logic::{High, Low, Unknown};
    let table = [
        (UnresolvedPolicy::Unknown, Unknown, Unknown),
        (UnresolvedPolicy::Low, Low, Low),
        (UnresolvedPolicy::High, High, High),
        (UnresolvedPolicy::Hold, Unknown, High),
    ];
    for (unresolved, floating, released) in table {
        let mut def = pad("PA0", PadKind::Drivable);
        def.electrical.unresolved = unresolved;
        let mut r = Rig::new(def, false);
        let u = r.cfg(1, IN);
        assert_eq!(r.level(), floating, "{unresolved:?}");
        // The policy does not hide the condition.
        let event = PadEvent::Unresolved {
            pad: r.p,
            value: dig(Logic::HighZ),
        };
        assert!(u.pads.contains(&(r.b, event)));
        r.ext(2, H);
        assert_eq!(r.level(), High);
        r.ext(3, Z);
        assert_eq!(r.level(), released, "{unresolved:?}");
    }
}

/// Reference: e200-rs requirements PAD-024, PAD-025
#[test]
fn thresholds_and_hysteresis() {
    use Logic::{High, Low, Unknown};
    let steps = [
        (1_100_000, Low, Low),
        (1_500_000, Unknown, Low),
        (1_900_000, High, Low),
        (2_300_000, High, High),
        (1_900_000, High, High),
        (1_300_000, Low, High),
        (1_155_000, Low, Low),
    ];
    for hysteresis in [false, true] {
        let mut r = Rig::plain();
        r.cfg(0, PadConfig { hysteresis, ..IN });
        for (uv, plain, schmitt) in steps {
            r.ext(1, Drive::analog(uv));
            let want = if hysteresis { schmitt } else { plain };
            assert_eq!(r.level(), want, "{uv} uV, hysteresis {hysteresis}");
        }
    }
}

/// Reference: e200-rs requirements PAD-024
#[test]
fn analog_switch() {
    let mut r = Rig::plain();
    r.ext(0, Drive::analog(1_234_567));
    assert_eq!(r.analog(), None);
    r.cfg(
        1,
        PadConfig {
            analog_enable: true,
            ..PadConfig::default()
        },
    );
    assert_eq!(r.analog(), Some(1_234_567));
    let u = r.ext(2, H);
    assert_eq!(r.analog(), Some(3_300_000));
    let event = PadEvent::Analog {
        pad: r.p,
        microvolts: Some(3_300_000),
    };
    assert!(u.pads.contains(&(r.b, event)));
    r.ext(3, Z);
    assert_eq!(r.analog(), None);
    // An analog output reaches the pin through the same switch, not through the output buffer.
    r.sig(4, GPIO, Drive::analog(500_000));
    assert_eq!(r.net(), NetValue::Analog(500_000));
    r.cfg(5, OUT);
    assert_eq!(r.net(), dig(Logic::HighZ));
}

/// Reference: e200-rs requirements PAD-025
#[test]
fn glitch_filter() {
    let mut def = pad("PA0", PadKind::Drivable);
    def.electrical.filter = 100;
    let mut r = Rig::new(def, false);
    r.ext(0, L);
    assert_eq!(wakes(&r.cfg(0, IN)), [100]);
    r.wake(100);
    assert_eq!(r.level(), Logic::Low);
    // A 60 ps pulse is dropped, and its wake does nothing.
    assert_eq!(wakes(&r.ext(200, H)), [300]);
    r.ext(260, L);
    assert!(r.wake(300).pads.is_empty());
    assert_eq!(r.level(), Logic::Low);
    // A new edge starts a new wait.
    assert_eq!(wakes(&r.ext(350, H)), [450]);
    r.wake(449);
    assert_eq!(r.level(), Logic::Low);
    r.wake(450);
    assert_eq!(r.level(), Logic::High);
}

/// Reference: e200-rs requirements PAD-026, PAD-021
#[test]
fn propagation_delays() {
    let mut def = pad("PA0", PadKind::Drivable);
    def.electrical.output_delay = 30;
    def.electrical.input_delay = 7;
    let mut r = Rig::new(def.clone(), true);
    r.sig(0, GPIO, L);
    assert_eq!(wakes(&r.cfg(0, INOUT)), [30]);
    let u = r.wake(30);
    assert_eq!((u.time, u.changes.len()), (t(30), 1));
    assert_eq!(wakes(&u), [37]);
    r.wake(37);
    assert_eq!(r.level(), Logic::Low);
    // A pulse shorter than the delay arrives complete.
    assert_eq!(wakes(&r.sig(100, GPIO, H)), [130]);
    assert_eq!(wakes(&r.sig(110, GPIO, L)), [140]);
    assert_eq!(r.net(), dig(Logic::Low));
    r.wake(130);
    assert_eq!(r.net(), dig(Logic::High));
    r.wake(137);
    assert_eq!(r.level(), Logic::High);
    r.wake(140);
    assert_eq!(r.net(), dig(Logic::Low));
    r.wake(147);
    assert_eq!(r.level(), Logic::Low);
    // Reset drops what is still on its way (TIME-012).
    r.sig(200, GPIO, H);
    r.f.reset(t(210), r.b).unwrap();
    r.wake(230);
    assert_ne!(r.net(), dig(Logic::High));

    // The functional mode has no delay.
    let mut r = Rig::new(def, false);
    r.sig(0, GPIO, H);
    assert!(wakes(&r.cfg(0, INOUT)).is_empty());
    assert_eq!(r.level(), Logic::High);
}

/// Reference: e200-rs requirements PAD-005, PAD-006
#[test]
fn output_mux_and_enables() {
    let mut def = pad("PA0", PadKind::Drivable);
    def.reset = PadConfig {
        pull_enable: true,
        pull: Pull::Up,
        ..PadConfig::default()
    };
    // This alternate function enables the driver by driving.
    def.sources.insert(2, source(PWM, false));
    let mut r = Rig::new(def, false);
    assert_eq!(r.net(), dig(Logic::High));
    r.sig(1, GPIO, L);
    r.sig(1, PWM, L);
    assert_eq!(r.net(), dig(Logic::High));
    r.cfg(
        2,
        PadConfig {
            select: 1,
            ..PadConfig::default()
        },
    );
    assert_eq!(r.net(), dig(Logic::HighZ));
    r.cfg(
        3,
        PadConfig {
            select: 2,
            ..PadConfig::default()
        },
    );
    assert_eq!(r.net(), dig(Logic::Low));
    // Only the selected signal matters.
    assert!(r.sig(4, GPIO, H).pads.is_empty());
    r.cfg(5, OUT);
    assert_eq!(r.net(), dig(Logic::High));
    // A reserved select turns both buffers off.
    let u = r.cfg(6, PadConfig { select: 9, ..INOUT });
    let event = PadEvent::ReservedSelect {
        selector: Selector::Pad(r.p),
        select: 9,
    };
    assert!(u.pads.contains(&(r.b, event)));
    assert_eq!(r.net(), dig(Logic::HighZ));
    r.ext(7, H);
    assert_eq!(r.level(), Logic::Unknown);
    r.f.reset(t(8), r.b).unwrap();
    r.ext(8, Z);
    assert_eq!(r.net(), dig(Logic::High));
}

/// Reference: e200-rs requirements PAD-005
#[test]
fn safe_mode_disables_unprotected_drivers() {
    let mut r = Rig::plain();
    r.sig(0, GPIO, H);
    r.cfg(0, OUT);
    r.f.set_safe_mode(t(1), r.b, true).unwrap();
    assert_eq!(r.net(), dig(Logic::HighZ));
    r.cfg(
        2,
        PadConfig {
            safe_mode_output: true,
            ..OUT
        },
    );
    assert_eq!(r.net(), dig(Logic::High));
    r.cfg(3, OUT);
    r.f.set_safe_mode(t(4), r.b, false).unwrap();
    assert_eq!(r.net(), dig(Logic::High));
}

/// Reference: e200-rs requirements PAD-007
#[test]
fn input_mux() {
    let mut bank = PadBank::new(false);
    let mut def = pad("PA0", PadKind::Drivable);
    def.reset = IN;
    let a = bank.add_pad(def.clone()).unwrap();
    def.name = "PA1".into();
    let b = bank.add_pad(def).unwrap();
    let rx = InputDef {
        name: "CAN0_RX".into(),
        reset: InputSelect::default(),
        sources: BTreeMap::from([
            (0, InputSource::Constant(true)),
            (1, InputSource::Pad(a)),
            (2, InputSource::Pad(b)),
            (3, InputSource::Signal(PWM)),
        ]),
    };
    let rx = bank.add_input(rx).unwrap();
    assert_eq!(bank.input_level(rx), Some(Logic::High));
    let mut f = Fabric::new();
    let (id, _) = f.add_bank(T0, "mcu", bank).unwrap();
    let level = |f: &Fabric| f.bank(id).unwrap().input_level(rx).unwrap();
    let pick = |f: &mut Fabric, select, invert| {
        f.select_input(t(1), id, rx, InputSelect { select, invert })
            .unwrap()
    };
    pick(&mut f, 0, true);
    assert_eq!(level(&f), Logic::Low);
    pick(&mut f, 1, false);
    assert_eq!(level(&f), Logic::Unknown);
    f.stimulate(t(1), id, a, L, STIM).unwrap();
    f.stimulate(t(1), id, b, H, STIM).unwrap();
    assert_eq!(level(&f), Logic::Low);
    let u = pick(&mut f, 2, false);
    let event = PadEvent::Input {
        input: rx,
        level: Logic::High,
    };
    assert_eq!(u.pads, [(id, event)]);
    pick(&mut f, 2, true);
    assert_eq!(level(&f), Logic::Low);
    // The unselected pad does not reach the input.
    let u = f.stimulate(t(1), id, a, H, STIM).unwrap();
    assert!(
        !u.pads
            .iter()
            .any(|(_, e)| matches!(e, PadEvent::Input { .. }))
    );
    // Module to module, without a pad.
    pick(&mut f, 3, false);
    assert_eq!(level(&f), Logic::Unknown);
    f.set_signal(t(1), id, PWM, H).unwrap();
    assert_eq!(level(&f), Logic::High);
    let u = pick(&mut f, 7, true);
    assert_eq!(level(&f), Logic::Unknown);
    let event = PadEvent::ReservedSelect {
        selector: Selector::Input(rx),
        select: 7,
    };
    assert_eq!(u.pads[0], (id, event));
    // The input buffer of the selected pad must be on.
    pick(&mut f, 1, false);
    assert_eq!(level(&f), Logic::High);
    f.configure(t(1), id, a, OUT).unwrap();
    assert_eq!(level(&f), Logic::Unknown);
}

/// Reference: e200-rs requirements PAD-003, PAD-031
#[test]
fn illegal_external_drives_are_rejected() {
    use PadKind::{Analog, Drivable, Ground, InputOnly, Reserved, Supply, Unbonded};
    for (kind, legal) in [
        (Drivable, true),
        (InputOnly, true),
        (Analog, true),
        (Supply, false),
        (Ground, false),
        (Reserved, false),
        (Unbonded, false),
    ] {
        for fault_drive in [false, true] {
            let mut def = pad("PA0", kind);
            def.fault_drive = fault_drive;
            let mut r = Rig::new(def, false);
            let drive = |r: &mut Rig, why| r.f.stimulate(T0, r.b, r.p, H, why);
            let stim = drive(&mut r, STIM);
            assert_eq!(stim.is_ok(), legal, "{kind:?}");
            if !legal {
                assert!(matches!(stim, Err(PadError::NotDrivable { .. })));
            }
            let fault = drive(&mut r, DriveReason::Fault);
            let allowed = legal || (fault_drive && kind != Unbonded);
            assert_eq!(fault.is_ok(), allowed, "{kind:?} {fault_drive}");
        }
    }
}

/// Reference: e200-rs requirements PAD-003, PAD-006
/// Reference: e200-rs requirements PAD-022.
#[test]
fn kinds_limit_the_driver() {
    for (kind, driven, read) in [
        (PadKind::InputOnly, false, Logic::Unknown),
        (PadKind::Analog, false, Logic::Unknown),
        (PadKind::Supply, false, Logic::Unknown),
        // An unbonded pad works on its own and reads itself back.
        (PadKind::Unbonded, true, Logic::High),
    ] {
        let mut r = Rig::new(pad("PA0", kind), false);
        r.sig(0, GPIO, H);
        r.cfg(0, INOUT);
        let s = r.f.bank(r.b).unwrap().status(r.p).unwrap();
        assert_eq!(s.drive == H, driven, "{kind:?}");
        assert_eq!(s.source_drive, H);
        assert_eq!(r.level(), read, "{kind:?}");
    }
}

/// Reference: e200-rs requirements PAD-027, PAD-028, PAD-029
#[test]
fn faults_reach_the_pad() {
    let mut r = Rig::plain();
    r.cfg(
        0,
        PadConfig {
            pull_enable: true,
            pull: Pull::Up,
            ..IN
        },
    );
    r.ext(0, L);
    assert_eq!(r.level(), Logic::Low);
    let pin = r.f.pin(r.b, r.p).unwrap();
    let net = r.f.nets().net_id("mcu.PA0").unwrap();
    let fault = |r: &mut Rig, f, want| {
        let (id, u) = r.f.nets_mut().apply_fault(t(1), f).unwrap();
        r.f.propagate(u).unwrap();
        assert_eq!(r.level(), want, "{f:?}");
        let u = r.f.nets_mut().remove_fault(t(1), id).unwrap();
        r.f.propagate(u).unwrap();
        assert_eq!(r.level(), Logic::Low, "after {f:?}");
    };
    // The broken wire leaves only the internal pull-up.
    fault(&mut r, Fault::Disconnect(pin), Logic::High);
    fault(&mut r, Fault::StuckNet { net, high: false }, Logic::Low);
    fault(&mut r, Fault::StuckNet { net, high: true }, Logic::Unknown);
    let ext = r.f.nets().endpoint_id("mcu.PA0:ext").unwrap();
    let stuck = Fault::StuckEndpoint {
        endpoint: ext,
        high: true,
    };
    fault(&mut r, stuck, Logic::High);
}

/// 300 pads on two linked devices behave alike before and after a snapshot, and the number of
/// changes per edge shows that only the affected nets are touched.
/// Reference: e200-rs requirements PAD-002, PAD-013, PAD-019, PAD-020, SNAP-001
#[test]
fn three_hundred_pads() {
    const N: u32 = 300;
    let mut f = Fabric::new();
    let mut ids = Vec::new();
    for name in ["a", "b"] {
        let mut bank = PadBank::new(false);
        for i in 0..N {
            let mut def = pad(&format!("P{i}"), PadKind::Drivable);
            def.sources = BTreeMap::from([(0, source(SignalId(i), true))]);
            def.reset = if name == "a" { OUT } else { IN };
            bank.add_pad(def).unwrap();
        }
        ids.push(f.add_bank(T0, name, bank).unwrap().0);
    }
    for i in 0..N {
        let net = |s: &str| f.nets().net_id(&format!("{s}.P{i}")).unwrap();
        let (x, y) = (net("a"), net("b"));
        let link = f.nets_mut().add_link(&format!("w{i}"), x, y).unwrap();
        let u = f.nets_mut().set_link(T0, link, true).unwrap();
        f.propagate(u).unwrap();
    }
    let start = std::time::Instant::now();
    let edges = 100_000u32;
    for e in 0..edges {
        let high = (e / N).is_multiple_of(2);
        let u = f
            .set_signal(
                t(u64::from(e)),
                ids[0],
                SignalId(e % N),
                Drive::strong(high),
            )
            .unwrap();
        assert_eq!(u.changes.len(), 2);
    }
    // A generous bound: this catches work that grows with the number of pads, not slow hosts.
    let took = start.elapsed();
    assert!(took.as_secs() < 10, "{edges} edges took {took:?}");
    let receiver = f.bank(ids[1]).unwrap();
    // Edge 99 999 belongs to round 333, so pads 0 to 99 were last set in round 333: Low.
    assert_eq!(
        receiver.level(receiver.pad_id("P0").unwrap()),
        Some(Logic::Low)
    );
    assert_eq!(
        receiver.level(receiver.pad_id("P299").unwrap()),
        Some(Logic::High)
    );

    let bytes = postcard::to_stdvec(&f).unwrap();
    let mut back: Fabric = postcard::from_bytes(&bytes).unwrap();
    assert_eq!(postcard::to_stdvec(&back).unwrap(), bytes);
    let now = t(u64::from(edges));
    assert_eq!(
        f.set_signal(now, ids[0], SignalId(7), H).unwrap(),
        back.set_signal(now, ids[0], SignalId(7), H).unwrap()
    );
}

/// A snapshot taken with a filter and both delay lines busy resumes identically.
/// Reference: e200-rs requirements SNAP-001, PAD-026
#[test]
fn snapshot_with_changes_in_flight() {
    let mut def = pad("PA0", PadKind::Drivable);
    def.electrical.output_delay = 30;
    def.electrical.input_delay = 40;
    def.electrical.filter = 5;
    let mut r = Rig::new(def, true);
    r.sig(0, GPIO, H);
    r.cfg(0, INOUT);
    r.wake(30);
    r.wake(35);
    r.sig(36, GPIO, L);
    let mut back: Fabric = postcard::from_bytes(&postcard::to_stdvec(&r.f).unwrap()).unwrap();
    for at in [66, 71, 75, 111] {
        assert_eq!(back.wake(t(at), r.b, r.p).unwrap(), r.wake(at));
    }
    assert_eq!(r.level(), Logic::Low);
}

/// Reference: e200-rs requirements PAD-002
#[test]
fn definitions_are_checked() {
    let mut bank = PadBank::new(false);
    let p = bank.add_pad(pad("PA0", PadKind::Drivable)).unwrap();
    assert_eq!(
        bank.add_pad(pad("PA0", PadKind::Drivable)),
        Err(PadError::DuplicateName("PA0".into()))
    );
    let other = {
        let mut b = PadBank::new(false);
        b.add_pad(pad("X", PadKind::Drivable)).unwrap();
        b.add_pad(pad("Y", PadKind::Drivable)).unwrap()
    };
    let input = |p| InputDef {
        name: "IN".into(),
        reset: InputSelect::default(),
        sources: BTreeMap::from([(0, InputSource::Pad(p))]),
    };
    assert_eq!(
        bank.add_input(input(other)),
        Err(PadError::UnknownPad(other))
    );
    let i: InputId = bank.add_input(input(p)).unwrap();
    assert_eq!(bank.input_id("IN"), Some(i));
}

#[test]
fn a_single_device_needs_no_name() {
    let mut bank = PadBank::new(false);
    let p = bank.add_pad(pad("PA0", PadKind::Drivable)).unwrap();
    let mut f = Fabric::new();
    let (b, _) = f.add_bank(T0, "", bank).unwrap();
    assert_eq!(f.nets().net_id("PA0"), f.net(b, p));
    assert_eq!(f.nets().endpoint_id("PA0:pad"), f.pin(b, p));
}
