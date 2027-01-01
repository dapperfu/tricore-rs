//! Level classes, supplies, differential pairs and faults, on a board of two pads.
use sim_kernel::SimTime;
use sim_nets::{Condition, Drive, Fault, Logic, NetValue, Rails, Thresholds};
use sim_pads::{
    BankId, DriveReason, Fabric, InputLevel, Lvds, LvdsElectrical, OutputSource, PadBank,
    PadConfig, PadDef, PadElectrical, PadError, PadEvent, PadId, PadKind, PadStatus, Pull,
    SignalId, UnresolvedPolicy,
};
use std::collections::BTreeMap;

const T0: SimTime = SimTime::ZERO;
const DATA: SignalId = SignalId(0);
const H: Drive = Drive::strong(true);
const L: Drive = Drive::strong(false);
const IN: PadConfig = PadConfig {
    select: 0,
    invert: false,
    output_enable: false,
    input_enable: true,
    mode: sim_pads::DriverMode::PushPull,
    pull_enable: false,
    pull: Pull::Down,
    hysteresis: true,
    input_level: 0,
    lvds: Lvds::Off,
    analog_enable: false,
    safe_mode_output: false,
    drive_strength: 0,
    slew: 0,
};
const OUT: PadConfig = PadConfig {
    output_enable: true,
    ..IN
};
const TX: PadConfig = PadConfig {
    lvds: Lvds::Transmit { amplitude: 1 },
    ..OUT
};
const RX: PadConfig = PadConfig {
    lvds: Lvds::Receive { terminated: true },
    ..IN
};

fn level(low: i64, high: i64) -> InputLevel {
    let limits = Thresholds::new(low, high).unwrap();
    InputLevel {
        thresholds: limits,
        hysteresis: limits,
        pull_up_max: 130,
        pull_down_max: 130,
    }
}

/// Class 0 scales with the supply, class 2 is TTL.
fn electrical(supply: i64) -> PadElectrical {
    PadElectrical {
        levels: BTreeMap::from([
            (0, level(supply * 44 / 100, supply * 70 / 100)),
            (2, level(800_000, 2_000_000)),
        ]),
        rails: Rails {
            low: 0,
            high: supply,
        },
        lvds: Some(LvdsElectrical {
            offset: 1_200_000,
            swing: [280_000, 320_000, 360_000, 440_000],
            thresholds: Thresholds::new(-100_000, 100_000).unwrap(),
        }),
        analog: false,
        filter: 0,
        input_delay: 0,
        output_delay: 0,
        unresolved: UnresolvedPolicy::Unknown,
        disabled_level: Logic::Unknown,
    }
}

/// Pads `P` and `N`, a pair. `N` carries the complement of the data.
struct Rig {
    f: Fabric,
    b: BankId,
    p: PadId,
    n: PadId,
}
impl Rig {
    fn new() -> Self {
        let mut bank = PadBank::new(false);
        let mut add = |name: &str, complement| {
            let source = OutputSource {
                signal: DATA,
                needs_enable: true,
                complement,
            };
            let def = PadDef {
                name: name.into(),
                kind: PadKind::Drivable,
                domain: "VEXT".into(),
                electrical: electrical(5_000_000),
                reset: PadConfig::default(),
                sources: BTreeMap::from([(0, source)]),
                fault_drive: false,
            };
            bank.add_pad(def).unwrap()
        };
        let (p, n) = (add("P", false), add("N", true));
        bank.add_pair(p, n).unwrap();
        let mut f = Fabric::new();
        let (b, _) = f.add_bank(T0, "mcu", bank).unwrap();
        Rig { f, b, p, n }
    }
    fn cfg(&mut self, pad: PadId, c: PadConfig) {
        self.f.configure(T0, self.b, pad, c).unwrap();
    }
    fn ext(&mut self, pad: PadId, d: Drive) -> Vec<(BankId, PadEvent)> {
        let why = DriveReason::Stimulus;
        self.f.stimulate(T0, self.b, pad, d, why).unwrap().pads
    }
    fn status(&self, pad: PadId) -> PadStatus {
        self.f.bank(self.b).unwrap().status(pad).unwrap()
    }
}

/// 1.5 V is low for the CMOS class at 5 V, and undefined for TTL. 2.5 V is the other way around.
#[test]
fn the_level_class_decides_about_a_voltage() {
    let mut r = Rig::new();
    let ttl = PadConfig {
        input_level: 2,
        ..IN
    };
    for (class, uv, want) in [
        (IN, 1_500_000, Logic::Low),
        (ttl, 1_500_000, Logic::Unknown),
        (IN, 2_500_000, Logic::Unknown),
        (ttl, 2_500_000, Logic::High),
    ] {
        r.cfg(r.p, PadConfig::default());
        r.ext(r.p, Drive::analog(uv));
        r.cfg(r.p, class);
        assert_eq!(r.status(r.p).level, want, "{class:?} {uv}");
    }
    // A class that the pad lacks passes logic levels and refuses voltages.
    let missing = PadConfig {
        input_level: 9,
        ..IN
    };
    r.cfg(r.p, missing);
    assert_eq!(r.status(r.p).level, Logic::Unknown);
    assert_eq!(r.status(r.p).input_level, None);
    r.ext(r.p, H);
    assert_eq!(r.status(r.p).level, Logic::High);
}

#[test]
fn the_supply_moves_the_limits_and_its_loss_turns_the_pad_off() {
    let mut r = Rig::new();
    r.cfg(r.p, IN);
    r.ext(r.p, Drive::analog(2_400_000));
    assert_eq!(r.status(r.p).level, Logic::Unknown);
    let mut set = |uv| {
        let e = electrical(uv);
        r.f.set_electrical(T0, r.b, r.p, e).unwrap();
        r.status(r.p)
    };
    // 0.7 of 3.3 V is 2.31 V.
    assert_eq!(set(3_300_000).level, Logic::High);
    let off = PadElectrical {
        rails: Rails { low: 0, high: 0 },
        ..electrical(5_000_000)
    };
    r.f.set_electrical(T0, r.b, r.p, off).unwrap();
    assert_eq!(r.status(r.p).level, Logic::Unknown);
    r.ext(r.p, Drive::Released);
    r.f.set_signal(T0, r.b, DATA, H).unwrap();
    r.cfg(r.p, OUT);
    assert_eq!(r.status(r.p).drive, Drive::Released);
    let on = electrical(5_000_000);
    r.f.set_electrical(T0, r.b, r.p, on).unwrap();
    assert_eq!(r.status(r.p).drive, H);
    assert_eq!(r.status(r.p).domain, "VEXT");
}

/// 1.2 V common mode and 320 mV swing put the pads at 1.36 V and 1.04 V.
#[test]
fn a_transmitting_pair_drives_complementary_voltages() {
    let mut r = Rig::new();
    r.cfg(r.p, TX);
    r.cfg(r.n, TX);
    for (data, p, n) in [(H, 1_360_000, 1_040_000), (L, 1_040_000, 1_360_000)] {
        r.f.set_signal(T0, r.b, DATA, data).unwrap();
        assert_eq!(r.status(r.p).net.value, NetValue::Analog(p));
        assert_eq!(r.status(r.n).net.value, NetValue::Analog(n));
    }
    // A single-ended input reads both voltages as low, so it cannot receive LVDS.
    assert_eq!(r.status(r.n).level, Logic::Low);
    // Back in CMOS mode the pads swing between the rails, still complementary.
    r.cfg(r.p, OUT);
    r.cfg(r.n, OUT);
    assert_eq!((r.status(r.p).drive, r.status(r.n).drive), (L, H));
}

#[test]
fn a_receiving_pair_compares_its_pads() {
    let mut r = Rig::new();
    r.cfg(r.p, RX);
    r.cfg(r.n, RX);
    let levels = |r: &Rig| (r.status(r.p).level, r.status(r.n).level);
    assert_eq!(levels(&r), (Logic::Unknown, Logic::Unknown));
    r.ext(r.p, Drive::analog(1_360_000));
    // One open wire leaves the pair undefined.
    assert_eq!(levels(&r), (Logic::Unknown, Logic::Unknown));
    r.ext(r.n, Drive::analog(1_040_000));
    assert_eq!(levels(&r), (Logic::High, Logic::Low));
    // Both pads at one voltage, the middle of an edge, keep the level.
    assert!(r.ext(r.p, Drive::analog(1_040_000)).is_empty());
    assert_eq!(levels(&r), (Logic::High, Logic::Low));
    r.ext(r.n, Drive::analog(1_360_000));
    assert_eq!(levels(&r), (Logic::Low, Logic::High));
    assert_eq!(r.status(r.p).partner, Some(r.n));
    // A short between the two wires is contention of the sources.
    let (a, b) = (r.f.net(r.b, r.p).unwrap(), r.f.net(r.b, r.n).unwrap());
    let (fault, u) = r.f.apply_fault(T0, Fault::Short(a, b)).unwrap();
    assert_eq!(u.reports[0].condition, Some(Condition::Contention));
    assert_eq!(levels(&r), (Logic::Unknown, Logic::Unknown));
    r.f.remove_fault(T0, fault).unwrap();
    assert_eq!(levels(&r), (Logic::Low, Logic::High));
}

#[test]
fn a_weak_driver_loses_to_a_healthy_one_and_shows_it_in_the_read_back() {
    let mut r = Rig::new();
    r.f.set_signal(T0, r.b, DATA, H).unwrap();
    r.cfg(r.p, OUT);
    let pin = r.f.pin(r.b, r.p).unwrap();
    r.f.apply_fault(T0, Fault::WeakEndpoint(pin)).unwrap();
    assert_eq!(r.status(r.p).level, Logic::High);
    r.ext(r.p, L);
    let s = r.status(r.p);
    assert_eq!((s.level, s.source_drive, s.drive), (Logic::Low, H, H));
    assert!(!s.net.contention);
}

#[test]
fn a_pad_has_one_partner() {
    let mut bank = PadBank::new(false);
    let ids: Vec<_> = ["A", "B", "C"]
        .into_iter()
        .map(|name| {
            let def = PadDef {
                name: name.into(),
                kind: PadKind::Drivable,
                domain: String::new(),
                electrical: electrical(5_000_000),
                reset: PadConfig::default(),
                sources: BTreeMap::new(),
                fault_drive: false,
            };
            bank.add_pad(def).unwrap()
        })
        .collect();
    let refused = |n: &str| Err(PadError::AlreadyPaired(n.into()));
    assert_eq!(bank.add_pair(ids[0], ids[0]), refused("A"));
    bank.add_pair(ids[0], ids[1]).unwrap();
    assert_eq!(bank.add_pair(ids[2], ids[1]), refused("B"));
}
