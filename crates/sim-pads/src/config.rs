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

/// Fixed electrical properties of a pad. Times are in picoseconds.
///
/// Reference: e200-rs requirements PAD-025, PAD-026
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadElectrical {
    /// Used while hysteresis is off.
    pub thresholds: Thresholds,
    /// Used while hysteresis is on.
    pub hysteresis: Thresholds,
    pub rails: Rails,
    /// The pad has an analog path behind its analog switch.
    pub analog: bool,
    /// A level must last this long to pass the input. Zero means no filter.
    pub filter: u64,
    pub input_delay: u64,
    pub output_delay: u64,
    pub unresolved: UnresolvedPolicy,
    /// What the peripheral sees while the input buffer is off. The SIUL and SIUL2 chapters do
    /// not specify it, so definitions leave it Unknown unless a manual states a level.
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

/// The configurable part of a pad, as set by MSCR on SIUL2 and PCR on SIUL parts.
///
/// Reference: e200-rs requirements PAD-005, PAD-009, PAD-012, PAD-022
/// Reference: MPC5744P Reference Manual Rev. 6, 16.2.11
/// Reference: MPC5607B Reference Manual Rev. 7.1, 21.5.3.8
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadConfig {
    /// Source signal select (SSS, PA).
    pub select: u8,
    /// Inverts the selected digital signal (INV).
    pub invert: bool,
    pub output_enable: bool,
    pub input_enable: bool,
    pub mode: DriverMode,
    pub pull_enable: bool,
    pub pull: Pull,
    pub hysteresis: bool,
    pub analog_enable: bool,
    /// Keeps the output driver on in safe mode (SMC).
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
    /// The driver also needs `output_enable`. True for all SIUL2 sources. On SIUL parts OBE
    /// applies to GPIO only, and an alternate function enables the driver by driving.
    pub needs_enable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadDef {
    /// Stable identifier within the device, such as `PA0`.
    pub name: String,
    pub kind: PadKind,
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

/// The configurable part of a peripheral input, as set by IMCR or PSMI.
///
/// Reference: MPC5744P Reference Manual Rev. 6, 16.2.12
/// Reference: MPC5607B Reference Manual Rev. 7.1, 21.5.3.9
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
