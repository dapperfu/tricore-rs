//! Boards: what is connected to the pads of a device.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

use crate::device::normal_pad_name;

/// Nets of a board that are no port pads.
const OTHER_NETS: [&str; 19] = [
    "3V3", "5V", "AREF", "CANH", "CANL", "ESR0", "ESR1", "GND", "IOREF", "NC", "PORST", "RESET",
    "TCK", "TMS", "TRST", "VAREF", "VAREF1", "VDD_USB", "VIN",
];

/// What a board pin is connected to.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum Net {
    /// A pad of the device, in the spelling of the pad file or as `AN<n>`.
    Pad(String),
    /// A supply, a reset pin, a bus line or nothing (`NC`).
    Other(String),
}

impl TryFrom<String> for Net {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        if normal_pad_name(&text).as_ref() == Some(&text) {
            Ok(Self::Pad(text))
        } else if OTHER_NETS.contains(&text.as_str()) {
            Ok(Self::Other(text))
        } else {
            Err(format!("`{text}` is neither a pad nor a known net"))
        }
    }
}

impl fmt::Display for Net {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Pad(name) | Self::Other(name)) = self;
        f.write_str(name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Low,
    High,
}

/// A validated board.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    pub schema: u32,
    pub name: String,
    /// Other names, such as the suffix that the code examples use.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Device family, for example `TC37x`.
    pub device: String,
    /// The part on the board, if known.
    pub variant: Option<String>,
    pub package: String,
    pub crystal_hz: u32,
    pub io_millivolts: Option<u32>,
    pub aref_millivolts: Option<u32>,
    /// Facts that no source gives.
    pub missing: Vec<String>,
    /// Pads that a fitted resistor pulls, with the level. They set the boot configuration.
    #[serde(default)]
    pub straps: BTreeMap<String, Level>,
    #[serde(default)]
    pub led: Vec<Led>,
    #[serde(default)]
    pub button: Vec<Button>,
    #[serde(default)]
    pub potentiometer: Vec<Potentiometer>,
    #[serde(default)]
    pub component: Vec<Component>,
    #[serde(default)]
    pub connector: Vec<Connector>,
    pub source: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Led {
    pub name: String,
    pub pad: Net,
    /// The level that lights the LED, if known.
    pub active: Option<Level>,
    pub color: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub name: String,
    pub pad: Net,
    /// The level while the button is pressed.
    pub active: Level,
    pub note: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Potentiometer {
    pub name: String,
    pub pad: Net,
    pub ohms: Option<u32>,
}

/// A part on the board that talks to a module of the device.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    pub name: String,
    /// `uart`, `can`, `spi`, `i2c`, `ethernet`, `sd` or `buzzer`.
    pub kind: String,
    pub part: Option<String>,
    /// False for a part that the board has a place for, but that is not assembled.
    #[serde(default = "fitted")]
    pub fitted: bool,
    /// The module that drives the part.
    pub module: Option<String>,
    /// I2C address, 7 bits.
    pub address: Option<u8>,
    /// Signal of `module`, named as in the pad file, to pad.
    #[serde(default)]
    pub signals: BTreeMap<String, String>,
    /// Pin of the part to a pad that software drives or reads.
    #[serde(default)]
    pub control: BTreeMap<String, String>,
    pub note: Option<String>,
}

fn fitted() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connector {
    pub name: String,
    pub note: Option<String>,
    pub pin: Vec<ConnectorPin>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectorPin {
    pub number: u32,
    /// Name printed on the board or given by the connector standard: `D13`, `A0`, `MOSI`.
    pub label: Option<String>,
    /// Everything that the pin is joined to. Several pads are shorted to each other.
    pub net: Vec<Net>,
}

impl Board {
    /// A connector pin by `<connector>.<number>` or `<connector>.<label>`, or by a label
    /// alone if only one connector has it: `X1.3`, `X303.D13`, `D13`.
    pub fn connector_pin(&self, name: &str) -> Option<&ConnectorPin> {
        let (connector, pin) = match name.split_once('.') {
            Some((connector, pin)) => (Some(connector), pin),
            None => (None, name),
        };
        let number = connector.and_then(|_| pin.parse().ok());
        let mut found = self
            .connector
            .iter()
            .filter(|c| connector.is_none_or(|name| c.name == name))
            .flat_map(|c| &c.pin)
            .filter(|p| p.label.as_deref() == Some(pin) || Some(p.number) == number);
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }
}
