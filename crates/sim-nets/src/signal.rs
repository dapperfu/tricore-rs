use serde::{Deserialize, Serialize};

/// Resolved digital state of a pad or net.
///
/// Reference: e200-rs requirements PAD-010
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Logic {
    Low,
    High,
    #[default]
    HighZ,
    Unknown,
}

impl Logic {
    pub fn from_bool(level: bool) -> Self {
        if level { Logic::High } else { Logic::Low }
    }
    /// The level as a boolean, or `None` for High-Z and Unknown (PAD-017).
    pub fn known(self) -> Option<bool> {
        match self {
            Logic::Low => Some(false),
            Logic::High => Some(true),
            Logic::HighZ | Logic::Unknown => None,
        }
    }
}

/// Drive strength. A stronger driver overrides a weaker one.
///
/// Purpose: Order an output, a resistor outside the chip and the pull inside a pad.
/// Rationale: Table 15 (3.3 V, page 24) and Table 17 (5 V, page 26) of the MPC5748G Data Sheet
/// Rev. 6 give the pull inside a pad as a current of 15 to 50 uA and 30 to 80 uA, and up to
/// 85 and 130 uA for an input-only pad. Across 10 kOhm that is less than the input thresholds
/// allow, so the resistor sets the level.
/// Assumptions: The MPC5744P has pads like that. Its data sheet is not in the references.
/// Constraints: A much larger resistor would lose on a board. Nothing here can tell.
/// Reference: e200-rs requirements PAD-011, PAD-012, PAD-013
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Strength {
    /// The pull-up or pull-down inside a pad.
    Weak,
    /// A resistor outside the chip, of about 10 kOhm or less.
    Resistor,
    /// An output or a source.
    Strong,
}

/// Resistances in Ohm that [`Strength::Resistor`] stands for.
///
/// At 10 kOhm the largest pull current of a pad still leaves the input at a valid level: 85 uA
/// from 3.15 V leave 0.73 of the supply, and an input-only pad needs 0.72. An output is specified
/// at 2 mA for 0.2 of the supply (Voh, Vol). From 5.5 V that takes at least 2.2 kOhm.
/// Source: MPC5748G Data Sheet Rev. 6, Tables 15 and 17, pages 23 to 26.
pub const PULL_OHMS: std::ops::RangeInclusive<u32> = 2_200..=10_000;

/// The value one driver puts on a net.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Level {
    Low,
    High,
    /// A driver that is active with an unknown level.
    Unknown,
    /// An analog source, in microvolts (PAD-024).
    Analog(i64),
}

/// One driver's contribution to a net, kept apart from the resolved state.
///
/// Reference: e200-rs requirements PAD-011, PAD-018
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Drive {
    #[default]
    Released,
    Active {
        level: Level,
        strength: Strength,
    },
}

impl Drive {
    pub const fn strong(high: bool) -> Self {
        Drive::Active {
            level: if high { Level::High } else { Level::Low },
            strength: Strength::Strong,
        }
    }
    pub const fn weak(high: bool) -> Self {
        Drive::Active {
            level: if high { Level::High } else { Level::Low },
            strength: Strength::Weak,
        }
    }
    pub const fn resistor(high: bool) -> Self {
        Drive::Active {
            level: if high { Level::High } else { Level::Low },
            strength: Strength::Resistor,
        }
    }
    pub const fn analog(microvolts: i64) -> Self {
        Drive::Active {
            level: Level::Analog(microvolts),
            strength: Strength::Strong,
        }
    }
}
