use serde::{Deserialize, Serialize};
use sim_nets::{Logic, Rails, Thresholds};
use std::collections::BTreeMap;

/// A pad of one bank, in definition order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PadId(pub(crate) u32);

/// A peripheral input behind the input multiplexer, in definition order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct InputId(pub(crate) u32);

impl PadId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}
impl InputId {
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// An output signal of a peripheral or GPIO channel. The device assigns the numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SignalId(pub u32);

/// Reference: e200-rs requirements PAD-003, PAD-031
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PadKind {
    /// Bonded bidirectional pad.
    Drivable,
    InputOnly,
    /// Analog input or output without a digital output driver.
    Analog,
    Supply,
    Ground,
    Reserved,
    /// Present in silicon but not on this package. It works, connected to nothing.
    Unbonded,
}

impl PadKind {
    pub(crate) fn has_output_driver(self) -> bool {
        matches!(self, Self::Drivable | Self::Unbonded)
    }
    pub(crate) fn is_signal(self) -> bool {
        !matches!(self, Self::Supply | Self::Ground | Self::Reserved)
    }
    pub(crate) fn accepts_stimulus(self) -> bool {
        matches!(self, Self::Drivable | Self::InputOnly | Self::Analog)
    }
}

/// Why something outside the device drives a pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DriveReason {
    Stimulus,
    Fault,
}

/// What an enabled input buffer outputs when the net has no defined level.
///
/// Reference: e200-rs requirements PAD-017
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UnresolvedPolicy {
    #[default]
    Unknown,
    Low,
    High,
    /// Keep the last known level.
    Hold,
}

/// One input level class of a pad, such as CMOS or TTL levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputLevel {
    /// Used while hysteresis is off.
    pub thresholds: Thresholds,
    /// Used while hysteresis is on.
    pub hysteresis: Thresholds,
    /// Largest current of the internal pull-up and pull-down in this class, in microamperes.
    /// Reported, without electrical effect: every pull is [`sim_nets::Strength::Weak`].
    pub pull_up_max: u32,
    pub pull_down_max: u32,
}

/// Levels of a differential pad pair, in microvolts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LvdsElectrical {
    /// Common mode voltage of the transmitter.
    pub offset: i64,
    /// Differential output voltage by amplitude setting.
    pub swing: [i64; 4],
    /// Limits of the differential input voltage.
    pub thresholds: Thresholds,
}

/// Electrical properties of a pad at its present supply. Times are in picoseconds.
///
/// Reference: e200-rs requirements PAD-025, PAD-026
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadElectrical {
    /// Level classes by [`PadConfig::input_level`]. In a class that is missing, a digital level
    /// passes and a voltage reads Unknown.
    pub levels: BTreeMap<u8, InputLevel>,
    /// Ground and supply of the pad. A pad without supply voltage neither drives nor reads.
    pub rails: Rails,
    pub lvds: Option<LvdsElectrical>,
    /// The pad has an analog path behind its analog switch.
    pub analog: bool,
    /// A level must last this long to pass the input. Zero means no filter.
    pub filter: u64,
    pub input_delay: u64,
    pub output_delay: u64,
    pub unresolved: UnresolvedPolicy,
    /// What the peripheral sees while the input buffer is off. Definitions leave it Unknown
    /// unless a manual states a level.
    pub disabled_level: Logic,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DriverMode {
    #[default]
    PushPull,
    OpenDrain,
    HighZ,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Pull {
    #[default]
    Down,
    Up,
}

/// Differential operation of a pad pair. It replaces the single-ended buffer of its direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Lvds {
    #[default]
    Off,
    /// `amplitude` selects an entry of [`LvdsElectrical::swing`].
    Transmit { amplitude: u8 },
    /// `terminated` reports the internal resistor between the pads. It has no electrical effect.
    Receive { terminated: bool },
}

/// The configurable part of a pad, as the pad registers of a device set it.
///
/// Reference: e200-rs requirements PAD-005, PAD-009, PAD-012, PAD-022
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadConfig {
    /// Source signal select: the output multiplexer position.
    pub select: u8,
    /// Inverts the selected digital signal.
    pub invert: bool,
    pub output_enable: bool,
    pub input_enable: bool,
    pub mode: DriverMode,
    pub pull_enable: bool,
    pub pull: Pull,
    pub hysteresis: bool,
    /// Input level class, a key of [`PadElectrical::levels`].
    pub input_level: u8,
    pub lvds: Lvds,
    pub analog_enable: bool,
    /// Keeps the output driver on in safe mode.
    pub safe_mode_output: bool,
    /// Reported, without electrical effect.
    pub drive_strength: u8,
    /// Reported, without electrical effect.
    pub slew: u8,
}

/// One choice of the output multiplexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputSource {
    pub signal: SignalId,
    /// The driver also needs `output_enable`. Without it, the source enables the driver by driving.
    pub needs_enable: bool,
    /// The pad carries the complement of the signal, as the negative pad of an LVDS pair does.
    pub complement: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadDef {
    /// Stable identifier within the device, such as `P33.9`.
    pub name: String,
    pub kind: PadKind,
    /// Name of the supply that feeds the pad, for diagnosis and for supply changes.
    pub domain: String,
    pub electrical: PadElectrical,
    pub reset: PadConfig,
    /// Sources by select value. A missing value is reserved.
    pub sources: BTreeMap<u8, OutputSource>,
    /// A fault model may drive this pad although its kind forbids stimulus.
    pub fault_drive: bool,
}

/// One choice of the input multiplexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputSource {
    Pad(PadId),
    /// Output of another module, inside the chip.
    Signal(SignalId),
    Constant(bool),
}

/// The configurable part of a peripheral input. A device whose modules select their own input
/// pads gives each alternative an input with one source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputSelect {
    pub select: u8,
    pub invert: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputDef {
    pub name: String,
    pub reset: InputSelect,
    /// Sources by select value. A missing value is reserved.
    pub sources: BTreeMap<u8, InputSource>,
}
