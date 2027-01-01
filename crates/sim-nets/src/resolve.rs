use crate::{Drive, Level, Logic, Strength};
use serde::{Deserialize, Serialize};

/// Resolved value of a net. Digital and analog values are never converted implicitly: use
/// [`Thresholds`] and [`Rails`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NetValue {
    Digital(Logic),
    /// Microvolts.
    Analog(i64),
}

/// Resolved state of a net, kept apart from the contributions that caused it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NetState {
    pub value: NetValue,
    /// Strength of the winning drivers, or `None` when nothing drives the net.
    pub strength: Option<Strength>,
    pub contention: bool,
}

impl NetState {
    pub const FLOATING: NetState = NetState {
        value: NetValue::Digital(Logic::HighZ),
        strength: None,
        contention: false,
    };
    /// The digital level, or `None` when the net carries an analog voltage.
    pub fn digital(self) -> Option<Logic> {
        match self.value {
            NetValue::Digital(l) => Some(l),
            NetValue::Analog(_) => None,
        }
    }
}

/// Purpose: Resolve all contributions on one electrical node.
///
/// The strongest class with an active driver decides and weaker classes are ignored. Within it:
///
/// | Drivers | Result |
/// |---|---|
/// | none | High-Z |
/// | equal levels, or equal voltages | that level or voltage |
/// | any driver of unknown level, no conflict | Unknown |
/// | Low and High | Unknown, contention |
/// | different voltages | Unknown, contention |
/// | analog and digital | Unknown, contention |
///
/// Rationale: A net has no supply rails, so a digital level has no voltage to compare with an
/// analog source. The mix is contention even when a receiver would read both the same way.
/// Reference: e200-rs requirements PAD-012, PAD-013, PAD-014, PAD-015, PAD-016
pub fn resolve(drives: impl IntoIterator<Item = Drive>) -> NetState {
    let mut top: Option<Strength> = None;
    let (mut low, mut high, mut unknown, mut mixed) = (false, false, false, false);
    let mut volts: Option<i64> = None;
    for drive in drives {
        let Drive::Active { level, strength } = drive else {
            continue;
        };
        if top.is_some_and(|t| strength < t) {
            continue;
        }
        if top != Some(strength) {
            top = Some(strength);
            (low, high, unknown, mixed, volts) = (false, false, false, false, None);
        }
        match level {
            Level::Low => low = true,
            Level::High => high = true,
            Level::Unknown => unknown = true,
            Level::Analog(uv) => {
                mixed |= volts.is_some_and(|v| v != uv);
                volts = Some(uv);
            }
        }
    }
    if top.is_none() {
        return NetState::FLOATING;
    }
    let digital = low || high || unknown;
    let contention = mixed || (low && high) || (volts.is_some() && digital);
    let value = match volts {
        _ if contention || unknown => NetValue::Digital(Logic::Unknown),
        Some(uv) => NetValue::Analog(uv),
        None => NetValue::Digital(Logic::from_bool(high)),
    };
    NetState {
        value,
        strength: top,
        contention,
    }
}

/// Input thresholds in microvolts: at or below `low_max` reads Low, at or above `high_min`
/// reads High.
///
/// Purpose: The only conversion from a voltage to a digital level.
/// Reference: e200-rs requirements PAD-017, PAD-024, PAD-025
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Thresholds {
    low_max: i64,
    high_min: i64,
}

impl Thresholds {
    /// Returns `None` unless `low_max` is below `high_min`.
    pub fn new(low_max: i64, high_min: i64) -> Option<Self> {
        (low_max < high_min).then_some(Thresholds { low_max, high_min })
    }
    /// Between the thresholds the level is Unknown, because no manual guarantees one.
    pub fn digitize(self, value: NetValue) -> Logic {
        self.digitize_from(value, Logic::Unknown)
    }
    /// Between the thresholds a buffer with hysteresis keeps `previous`.
    pub fn digitize_from(self, value: NetValue, previous: Logic) -> Logic {
        match value {
            NetValue::Digital(l) => l,
            NetValue::Analog(uv) if uv <= self.low_max => Logic::Low,
            NetValue::Analog(uv) if uv >= self.high_min => Logic::High,
            NetValue::Analog(_) => previous,
        }
    }
}

/// Voltages that an analog receiver assigns to digital levels, in microvolts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rails {
    pub low: i64,
    pub high: i64,
}

impl Rails {
    /// `None` for High-Z and Unknown: they have no defined voltage.
    pub fn microvolts(self, value: NetValue) -> Option<i64> {
        match value {
            NetValue::Analog(uv) => Some(uv),
            NetValue::Digital(l) => l.known().map(|h| if h { self.high } else { self.low }),
        }
    }
}
