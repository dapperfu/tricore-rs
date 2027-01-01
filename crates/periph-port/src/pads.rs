//! Electrical data of the AURIX pad types, and the pads of a device built from a neutral list.
use crate::decode::LEVEL_GRADE_4;
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_nets::{Logic, Rails, Thresholds};
use sim_pads::{
    BankId, Fabric, FabricUpdate, InputLevel, LvdsElectrical, OutputSource, PadBank, PadConfig,
    PadDef, PadElectrical, PadError, PadKind, SignalId, UnresolvedPolicy,
};
use std::collections::BTreeMap;
use std::fmt;

/// The buffer type column of the pin tables.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PadType {
    Slow,
    Fast,
    RFast,
    /// Analog input with a general-purpose input (P40, P41, P20.2).
    ClassS,
    /// Analog input only.
    ClassD,
    /// Reset input with fixed TTL levels and a spike filter.
    Porst,
}

/// Output driver setting of a PDx value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Driver {
    StrongSharp,
    StrongMedium,
    Medium,
    Rgmii,
}

impl Driver {
    /// Smallest, typical and largest output resistance in Ohm.
    pub fn ohms(self) -> (u32, u32, u32) {
        match self {
            Driver::StrongSharp | Driver::StrongMedium => (31, 55, 80),
            Driver::Medium => (125, 225, 320),
            Driver::Rgmii => (8, 20, 30),
        }
    }
}

impl PadType {
    /// The driver that `PadConfig::drive_strength`, the PDx field, selects. `None` is reserved,
    /// or a pad without an output. A slow pad has only the medium driver; its sharp edge is the
    /// strong driver setting with medium edge in the data sheet, with medium driver resistance.
    /// Reference: AURIX TC37x User's Manual V2.0.0, tables 113 to 115
    /// Reference: infineon-sak-tc37x-datasheet-en.pdf, tables 3-7 to 3-12 and 3-17 to 3-19
    pub fn driver(self, pd: u8) -> Option<Driver> {
        match (self, pd & 3) {
            (PadType::Slow, _) | (PadType::Fast | PadType::RFast, 2) => Some(Driver::Medium),
            (PadType::Fast | PadType::RFast, 0) => Some(Driver::StrongSharp),
            (PadType::Fast | PadType::RFast, 1) => Some(Driver::StrongMedium),
            (PadType::RFast, 3) => Some(Driver::Rgmii),
            _ => None,
        }
    }
}

/// One source of the output multiplexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadSource {
    pub signal: SignalId,
    /// The pad carries the inverted signal, such as SCLKN when the module only has SCLK.
    pub complement: bool,
}

/// One pad of a device, without electrical detail.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadSpec {
    /// Such as `P33.9`, `AN11` or `PORST`.
    pub name: String,
    pub kind: PadKind,
    pub pad_type: PadType,
    /// Supply of the pad, such as `VEXT`, `VFLEX`, `VEVRSB` or `VDDM`.
    pub domain: String,
    /// The pad also is an EVADC channel.
    pub analog: bool,
    /// The pad has the RGMII input buffer.
    pub rgmii_input: bool,
    /// Name of the other pad of an LVDS pair. One of the two has to name the other.
    pub lvds_partner: Option<String>,
    /// By PadConfig::select: 0 is the OUT bit, 1 to 7 are ALT1 to ALT7, 8 is the module that PCSR
    /// selects. A missing value is reserved.
    pub sources: BTreeMap<u8, PadSource>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    UnknownDomain { pad: String, domain: String },
    UnknownPartner { pad: String, partner: String },
    Pad(PadError),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownDomain { pad, domain } => {
                write!(f, "pad {pad} needs the voltage of supply {domain}")
            }
            Self::UnknownPartner { pad, partner } => {
                write!(f, "the LVDS partner {partner} of pad {pad} does not exist")
            }
            Self::Pad(e) => e.fmt(f),
        }
    }
}
impl std::error::Error for BuildError {}
impl From<PadError> for BuildError {
    fn from(e: PadError) -> Self {
        Self::Pad(e)
    }
}

/// From this supply on, the 5 V pad parameters apply.
const FIVE_VOLT_RANGE: i64 = 4_500_000;

/// Input limits in microvolts and largest pull currents (up, down) in microamperes.
type Limits = (i64, i64, u32, u32);

fn automotive(supply: i64) -> Limits {
    if supply >= FIVE_VOLT_RANGE {
        (supply * 44 / 100, supply * 70 / 100, 130, 130)
    } else {
        (supply * 42 / 100, supply * 70 / 100, 80, 105)
    }
}
const TTL_5V: Limits = (800_000, 2_000_000, 130, 130);
const TTL_3V3: Limits = (800_000, 2_000_000, 80, 115);
const TTL_DEGRADED: Limits = (500_000, 1_400_000, 80, 105);
const RGMII: Limits = (1_000_000, 1_900_000, 80, 105);

/// Purpose: Give a pad type its data sheet values at a supply voltage in microvolts.
/// Rationale: The level classes are keyed by PLx, plus `LEVEL_GRADE_4` while PDx is 3. PLx = 3 is
/// only defined at 3.3 V, so at 5 V it is missing and a voltage then reads as undefined.
/// Assumptions: All members of the family have the values of the TC37x.
/// Requirements: None
/// Plans: 73@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: infineon-sak-tc37x-datasheet-en.pdf, tables 3-6 to 3-15 and 3-20
/// Reference: AURIX TC37x User's Manual V2.0.0, table 116
pub fn electrical(spec: &PadSpec, supply: i64) -> PadElectrical {
    let five = supply >= FIVE_VOLT_RANGE;
    let low_ttl = if five { TTL_5V } else { TTL_DEGRADED };
    let mut classes: Vec<(u8, Limits)> = match spec.pad_type {
        PadType::ClassD => Vec::new(),
        PadType::Porst => (0..4).map(|pl| (pl, low_ttl)).collect(),
        _ => {
            let al = automotive(supply);
            let mut list = vec![(0, al), (1, al), (2, low_ttl)];
            list.extend((!five).then_some((3, TTL_3V3)));
            list
        }
    };
    let grade_4: Vec<_> = if spec.rgmii_input {
        (0..4)
            .filter(|_| !five)
            .map(|pl| (pl + LEVEL_GRADE_4, RGMII))
            .collect()
    } else {
        classes
            .iter()
            .map(|(pl, l)| (pl + LEVEL_GRADE_4, *l))
            .collect()
    };
    classes.extend(grade_4);
    let level = |(class, (low, high, pull_up_max, pull_down_max)): (u8, Limits)| {
        let limits = Thresholds::new(low, high)?;
        let level = InputLevel {
            thresholds: limits,
            hysteresis: limits,
            pull_up_max,
            pull_down_max,
        };
        Some((class, level))
    };
    PadElectrical {
        levels: classes.into_iter().filter_map(level).collect(),
        rails: Rails {
            low: 0,
            high: supply,
        },
        lvds: Thresholds::new(-100_000, 100_000).map(|thresholds| LvdsElectrical {
            offset: 1_200_000,
            // The middle of each VOD range.
            swing: [285_000, 325_000, 365_000, 440_000],
            thresholds,
        }),
        analog: spec.analog,
        // The spike filter surely passes a pulse of 260 ns.
        filter: if spec.pad_type == PadType::Porst {
            260_000
        } else {
            0
        },
        input_delay: 0,
        output_delay: 0,
        unresolved: UnresolvedPolicy::Unknown,
        disabled_level: Logic::Unknown,
    }
}

fn definition(spec: &PadSpec, supply: i64) -> PadDef {
    PadDef {
        name: spec.name.clone(),
        kind: spec.kind,
        domain: spec.domain.clone(),
        electrical: electrical(spec, supply),
        // Until its port module speaks, a pad is a tri-state input.
        reset: PadConfig {
            input_enable: true,
            hysteresis: true,
            analog_enable: true,
            ..PadConfig::default()
        },
        sources: spec
            .sources
            .iter()
            .map(|(select, s)| {
                let source = OutputSource {
                    signal: s.signal,
                    needs_enable: true,
                    complement: s.complement,
                };
                (*select, source)
            })
            .collect(),
        fault_drive: false,
    }
}

/// Purpose: Turn the pad list of a device into its pad bank. `supplies` has the voltage of each
/// domain in microvolts, as the board wires it.
/// Requirements: None
/// Plans: 73@plans/20270101_013114_tricore-emulator-parallel-build.md
pub fn build_bank(
    specs: &[PadSpec],
    supplies: &BTreeMap<String, i64>,
    delays: bool,
) -> Result<PadBank, BuildError> {
    let mut bank = PadBank::new(delays);
    for spec in specs {
        let supply = supplies
            .get(&spec.domain)
            .ok_or_else(|| BuildError::UnknownDomain {
                pad: spec.name.clone(),
                domain: spec.domain.clone(),
            })?;
        bank.add_pad(definition(spec, *supply))?;
    }
    for spec in specs {
        let Some(partner) = &spec.lvds_partner else {
            continue;
        };
        let unknown = || BuildError::UnknownPartner {
            pad: spec.name.clone(),
            partner: partner.clone(),
        };
        let own = bank.pad_id(&spec.name).ok_or_else(unknown)?;
        let other = bank.pad_id(partner).ok_or_else(unknown)?;
        // A list may name the pair from both sides.
        if bank.partner(own) != Some(other) {
            bank.add_pair(own, other)?;
        }
    }
    Ok(bank)
}

/// Changes the voltage of a supply domain. The pads on it get new levels and limits, and at zero
/// volts they switch off.
pub fn set_supply(
    fabric: &mut Fabric,
    now: SimTime,
    bank: BankId,
    specs: &[PadSpec],
    domain: &str,
    microvolts: i64,
) -> Result<Vec<FabricUpdate>, PadError> {
    specs
        .iter()
        .filter(|s| s.domain == domain)
        .filter_map(|s| Some((s, fabric.bank(bank)?.pad_id(&s.name)?)))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|(s, pad)| fabric.set_electrical(now, bank, pad, electrical(s, microvolts)))
        .collect()
}

/// Port and pin number of a pad name such as `P33.9`.
pub fn port_pin(name: &str) -> Option<(u8, u8)> {
    let (port, pin) = name.strip_prefix('P')?.split_once('.')?;
    let pin = pin.parse().ok().filter(|p| *p < 16)?;
    Some((port.parse().ok()?, pin))
}
