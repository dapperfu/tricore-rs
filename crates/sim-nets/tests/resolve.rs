//! Resolution truth tables worked by hand from the rules of PAD-012 to PAD-016.
use sim_nets::{Drive, Level, Logic, NetState, NetValue, Rails, Strength, Thresholds, resolve};

const Z: Drive = Drive::Released;
const L: Drive = Drive::strong(false);
const H: Drive = Drive::strong(true);
const PD: Drive = Drive::weak(false);
const PU: Drive = Drive::weak(true);
const RD: Drive = Drive::resistor(false);
const RU: Drive = Drive::resistor(true);
const X: Drive = Drive::Active {
    level: Level::Unknown,
    strength: Strength::Strong,
};
const WX: Drive = Drive::Active {
    level: Level::Unknown,
    strength: Strength::Weak,
};
const V1: Drive = Drive::analog(1_000_000);
const V2: Drive = Drive::analog(2_000_000);
const WV: Drive = Drive::Active {
    level: Level::Analog(500_000),
    strength: Strength::Weak,
};

fn dig(l: Logic, s: Strength) -> NetState {
    NetState {
        value: NetValue::Digital(l),
        strength: Some(s),
        contention: false,
    }
}
fn fight(s: Strength) -> NetState {
    NetState {
        contention: true,
        ..dig(Logic::Unknown, s)
    }
}
fn ana(uv: i64, s: Strength) -> NetState {
    NetState {
        value: NetValue::Analog(uv),
        ..dig(Logic::Unknown, s)
    }
}

/// Reference: e200-rs requirements PAD-012, PAD-013, PAD-014, PAD-015, PAD-016, PAD-024
/// Reference: e200-rs requirements PAD-010.
#[test]
fn truth_table() {
    use Logic::{High, Low, Unknown};
    use Strength::{Resistor, Strong, Weak};
    let table: &[(&[Drive], NetState)] = &[
        (&[], NetState::FLOATING),
        (&[Z, Z], NetState::FLOATING),
        (&[L, Z], dig(Low, Strong)),
        (&[H, Z], dig(High, Strong)),
        (&[L, L], dig(Low, Strong)),
        (&[H, H], dig(High, Strong)),
        (&[L, H], fight(Strong)),
        (&[L, H, H], fight(Strong)),
        (&[PU], dig(High, Weak)),
        (&[RU], dig(High, Resistor)),
        (&[RU, PD], dig(High, Resistor)),
        (&[RD, PU, PU], dig(Low, Resistor)),
        (&[RU, WX], dig(High, Resistor)),
        (&[RU, WV], dig(High, Resistor)),
        (&[RU, RU], dig(High, Resistor)),
        (&[RU, RD], fight(Resistor)),
        (&[RU, RD, PU], fight(Resistor)),
        (&[RU, L, PU], dig(Low, Strong)),
        (&[RD, X], dig(Unknown, Strong)),
        (&[PD], dig(Low, Weak)),
        (&[PU, PU], dig(High, Weak)),
        (&[PU, PD], fight(Weak)),
        (&[PU, L], dig(Low, Strong)),
        (&[PD, H], dig(High, Strong)),
        // A fight between resistors does not matter once an output drives.
        (&[PU, PD, H], dig(High, Strong)),
        (&[X], dig(Unknown, Strong)),
        (&[X, L], dig(Unknown, Strong)),
        (&[X, PU], dig(Unknown, Strong)),
        (&[WX, H], dig(High, Strong)),
        (&[X, L, H], fight(Strong)),
        (&[V1], ana(1_000_000, Strong)),
        (&[V1, V1], ana(1_000_000, Strong)),
        (&[V1, V2], fight(Strong)),
        (&[V1, PU], ana(1_000_000, Strong)),
        (&[V1, H], fight(Strong)),
        (&[V1, L], fight(Strong)),
        (&[V1, X], fight(Strong)),
        (&[WV], ana(500_000, Weak)),
        (&[WV, H], dig(High, Strong)),
        (&[WV, V1], ana(1_000_000, Strong)),
        (&[WV, PU], fight(Weak)),
    ];
    for (drives, want) in table {
        assert_eq!(resolve(drives.iter().copied()), *want, "{drives:?}");
        assert_eq!(
            resolve(drives.iter().rev().copied()),
            *want,
            "reversed {drives:?}"
        );
    }
}

/// Reference: e200-rs requirements PAD-017, PAD-025
#[test]
fn thresholds_and_rails() {
    let t = Thresholds::new(1_000_000, 2_000_000).unwrap();
    let at = |uv| t.digitize(NetValue::Analog(uv));
    assert_eq!(at(-300_000), Logic::Low);
    assert_eq!(at(1_000_000), Logic::Low);
    assert_eq!(at(1_000_001), Logic::Unknown);
    assert_eq!(at(1_999_999), Logic::Unknown);
    assert_eq!(at(2_000_000), Logic::High);
    let mid = NetValue::Analog(1_500_000);
    for previous in [Logic::Low, Logic::High, Logic::Unknown] {
        assert_eq!(t.digitize_from(mid, previous), previous);
    }
    for l in [Logic::Low, Logic::High, Logic::HighZ, Logic::Unknown] {
        assert_eq!(t.digitize(NetValue::Digital(l)), l);
    }
    assert!(Thresholds::new(5, 5).is_none());

    let rails = Rails {
        low: 0,
        high: 3_300_000,
    };
    let volts = |l| rails.microvolts(NetValue::Digital(l));
    assert_eq!(volts(Logic::High), Some(3_300_000));
    assert_eq!(volts(Logic::Low), Some(0));
    assert_eq!(volts(Logic::HighZ), None);
    assert_eq!(volts(Logic::Unknown), None);
    assert_eq!(rails.microvolts(mid), Some(1_500_000));
}
