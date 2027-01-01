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
/// Rationale: The TC37x pads pull with at most 130 uA at 5 V, and with at most 80 uA up and 115 uA
/// down at 3.3 V. Across 10 kOhm that leaves the input at a valid level, so the resistor decides.
/// Outputs have 320 Ohm or less.
/// Constraints: A much larger resistor would lose on a board. Nothing here can tell.
/// Requirements: None
/// Plans: 73@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: e200-rs requirements PAD-011, PAD-012, PAD-013
/// Reference: infineon-sak-tc37x-datasheet-en.pdf, tables 3-7 to 3-12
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
/// Upper end: 130 uA through 10 kOhm take 1.3 V from a 5 V supply and leave 0.74 of it, and a high
/// level needs 0.7. At 3.3 V the worst pull-down, 105 uA, takes 1.05 V and leaves 0.68. That corner
/// is accepted, because typical pulls are far from it. Lower end: 2.2 kOhm at 5.5 V load a medium
/// driver of at most 320 Ohm with 2.2 mA, close to the 2 mA at which that value is specified.
/// Source: TC37x Data Sheet V1.1, tables 3-7 to 3-10.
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
    /// The same level with at most the strength `limit`.
    pub fn limited(self, limit: Strength) -> Self {
        match self {
            Drive::Active { level, strength } => Drive::Active {
                level,
                strength: strength.min(limit),
            },
            Drive::Released => self,
        }
    }
    pub const fn analog(microvolts: i64) -> Self {
        Drive::Active {
            level: Level::Analog(microvolts),
            strength: Strength::Strong,
        }
    }
}
