//! The tables of the device and package files, as written in TOML.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

/// The `schema` value of all files of this version.
pub const SCHEMA: u32 = 1;

/// A signal of a module: the `MODULE_x` and the middle token of the iLLD `_PinMap` symbol.
/// `IfxAsclin0_TX_P14_0_OUT` is module `ASCLIN0`, signal `TX`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize)]
#[serde(try_from = "String")]
pub struct Signal {
    pub module: String,
    pub name: String,
}

impl TryFrom<String> for Signal {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        match text.split_once('.') {
            Some((module, name)) if !module.is_empty() && !name.is_empty() => Ok(Self {
                module: module.to_owned(),
                name: name.to_owned(),
            }),
            _ => Err(format!("`{text}` is not MODULE.SIGNAL")),
        }
    }
}

impl fmt::Display for Signal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.module, self.name)
    }
}

/// An output of a pad. `alt` is the value of the low three bits of `PCx` (1 to 7).
/// Value 0 marks an output that the module switches on past the port control, such as
/// `GETH.MDIO`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct Output {
    pub alt: u8,
    pub signal: Signal,
}

impl TryFrom<String> for Output {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        let (alt, signal) = text
            .split_once(':')
            .ok_or_else(|| format!("`{text}` is not ALT:MODULE.SIGNAL"))?;
        match alt.parse() {
            Ok(alt @ 0..=7) => Ok(Self {
                alt,
                signal: signal.to_owned().try_into()?,
            }),
            _ => Err(format!("`{text}`: the alternate output is 0 to 7")),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceFile {
    pub schema: u32,
    /// Family name, for example `TC37x`.
    pub name: String,
    /// Facts that no source gives.
    pub missing: Vec<String>,
    pub default_crystal_hz: u32,
    pub max_cpu_hz: u32,
    pub cpu: Vec<Cpu>,
    pub variant: Vec<Variant>,
    pub memory: Vec<Memory>,
    pub peripheral: Vec<Peripheral>,
    /// Table or key to the document it comes from.
    pub source: BTreeMap<String, String>,
}

/// A CPU. Sizes are in bytes; 0 means that the CPU has no such memory.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cpu {
    pub name: String,
    pub core_id: u32,
    pub lockstep: bool,
    pub pspr: u32,
    pub dspr: u32,
    pub dlmu: u32,
    pub pcache: u32,
    pub dcache: u32,
}

/// An orderable part. One name occurs several times when steps, packages or speeds differ.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variant {
    pub name: String,
    pub package: String,
    /// Value of `SCU_CHIPID`.
    pub chip_id: u32,
    pub cpus: u32,
    pub lockstep_cpus: u32,
    pub max_cpu_hz: u32,
    /// Bytes.
    pub program_flash: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum MemoryKind {
    Dspr,
    Dcache,
    Dtag,
    Pspr,
    Pcache,
    Ptag,
    Dlmu,
    Pflash,
    EraseCounter,
    Dflash,
    Ucb,
    ConfigSector,
    Brom,
    Olda,
    Lmu,
    Dam,
    Emem,
    Trace,
    External,
    Standby,
    SpuConfig,
}

/// A memory. `base` is the address in the non-cached segment where there are two.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    pub name: String,
    pub kind: MemoryKind,
    pub base: u32,
    pub size: u32,
    /// The same bytes in the cached segment.
    pub cached: Option<u32>,
    /// The same bytes at a third place.
    pub mirror: Option<u32>,
    /// The CPU that the memory belongs to.
    pub owner: Option<String>,
}

impl Memory {
    /// All start addresses of the memory.
    pub fn bases(&self) -> impl Iterator<Item = u32> + use<> {
        [Some(self.base), self.cached, self.mirror]
            .into_iter()
            .flatten()
    }

    /// The offset of an address in the memory, through any of its views.
    pub fn offset(&self, address: u32) -> Option<u32> {
        self.bases()
            .filter_map(|base| address.checked_sub(base))
            .find(|offset| *offset < self.size)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Peripheral {
    /// Name as in iLLD `MODULE_x`.
    pub name: String,
    /// Module type, for example `ASCLIN` or `PORT`.
    pub kind: String,
    pub base: u32,
    pub size: u32,
    /// Counts and masks that differ between instances.
    #[serde(default)]
    pub instance: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RequestFile {
    pub schema: u32,
    pub name: String,
    #[serde(rename = "missing")]
    pub _missing: Vec<String>,
    pub request: Vec<Request>,
    #[serde(rename = "source")]
    pub _source: BTreeMap<String, String>,
}

/// A service request node.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    /// Offset of the register in the `SRC` module, divided by 4.
    pub index: u16,
    pub register: String,
    pub module: String,
    pub line: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PadFile {
    pub schema: u32,
    pub name: String,
    pub missing: Vec<String>,
    /// Places where the sources contradict each other, and which one was used.
    pub conflicts: Vec<String>,
    pub pad: Vec<Pad>,
    pub tout: Vec<Tout>,
    pub tim: Vec<Tim>,
    pub source: BTreeMap<String, String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PadKind {
    /// Port pin with an output driver.
    Gpio,
    /// Port pin without an output driver.
    Input,
    /// Analog input without a port pin.
    Analog,
}

/// The pull device of a pad around reset, in the abbreviations of the data sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Pull {
    /// Pull-up during reset.
    PU,
    /// Pull-up during reset if HWCFG6 (P14.4) is high, else none.
    PU1,
    /// Pull-up during startup and reset, whatever HWCFG6 is.
    PU2,
    /// Pull-down during reset and while the debug port uses the pad, else pull-up.
    #[serde(rename = "PD+PU2")]
    PdPu2,
    HighZ,
}

/// A pad. Electrical data is absent where no data sheet is available.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pad {
    /// `P<port, two digits>.<pin>`, or `AN<n>` for a pad without a port pin.
    pub name: String,
    pub kind: PadKind,
    /// The `AN<n>` name of a port pin that is also an analog input.
    pub analog_name: Option<String>,
    /// Pad types of the data sheet, joined by `+`: `SLOW`, `FAST`, `RFAST`, `RGMII`,
    /// `LVDS_TX`, `LVDS_RX`, `S`, `D`.
    pub buffer: Option<String>,
    /// Supply of the pad, for example `VEXT`.
    pub domain: Option<String>,
    pub pull: Option<Pull>,
    /// Emergency stop class of the data sheet.
    pub emergency_stop: Option<String>,
    #[serde(default)]
    pub out: Vec<Output>,
    #[serde(default, rename = "in")]
    pub inputs: Vec<Signal>,
    #[serde(default)]
    pub analog: Vec<Signal>,
}

impl Pad {
    /// Port and pin number of a port pad.
    pub fn port_pin(&self) -> Option<(u8, u8)> {
        let (port, pin) = self.name.strip_prefix('P')?.split_once('.')?;
        Some((port.parse().ok()?, pin.parse().ok()?))
    }

    /// The sources of one alternate output. P11.6 has two on ALT6: the mode of GETH selects.
    pub fn alt(&self, alt: u8) -> impl Iterator<Item = &Signal> {
        self.out
            .iter()
            .filter(move |o| o.alt == alt)
            .map(|o| &o.signal)
    }

    pub(crate) fn carries(&self, module: &str, name: &str) -> bool {
        let out = self.out.iter().map(|o| &o.signal);
        out.chain(&self.inputs)
            .chain(&self.analog)
            .any(|s| s.module == module && s.name == name)
    }
}

/// A GTM output. Index of `source` is the value of its `TOUTSEL` field; `-` is reserved and
/// a trailing `N` is the inverted output of the dead time unit. Values past the end select
/// the same as the last one.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tout {
    pub number: u16,
    #[serde(default)]
    pub pads: Vec<String>,
    pub source: Vec<String>,
}

/// A GTM TIM channel. Index of `source` is the value of its `CHxSEL` field: a pad, the
/// name of an internal source, or `-` for reserved.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tim {
    pub tim: u8,
    pub channel: u8,
    pub source: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    pub schema: u32,
    /// Device and package, for example `TC37x-LQFP176`.
    pub name: String,
    pub missing: Vec<String>,
    pub device: String,
    /// Package name, for example `LQFP176`.
    pub package: String,
    /// The bonded pads.
    pub pads: Vec<String>,
    /// Pin or ball to pad or supply. Empty where no data sheet is available.
    #[serde(default)]
    pub pin: BTreeMap<String, String>,
    pub source: BTreeMap<String, String>,
}

impl Package {
    pub fn is_bonded(&self, pad: &str) -> bool {
        self.pads.iter().any(|p| p == pad)
    }

    /// The pin or ball of a pad.
    pub fn pin_of(&self, pad: &str) -> Option<&str> {
        let found = self.pin.iter().find(|(_, name)| *name == pad)?;
        Some(found.0)
    }
}
