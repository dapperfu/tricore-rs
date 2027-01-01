//! A device family with its packages, and the searches in it.

use crate::error::{DefinitionError, Text, parse};
use crate::schema::{
    DeviceFile, Memory, Package, Pad, PadFile, Peripheral, Request, RequestFile, Tim, Tout, Variant,
};
use crate::validate;

/// The texts of one device.
#[derive(Clone, Copy, Debug)]
pub struct DeviceTexts<'a> {
    pub device: Text<'a>,
    pub requests: Text<'a>,
    pub pads: Text<'a>,
    pub packages: &'a [Text<'a>],
}

/// A validated device family.
#[derive(Clone, Debug)]
pub struct Device {
    pub silicon: DeviceFile,
    pub requests: Vec<Request>,
    pub pads: PadFile,
    pub packages: Vec<Package>,
}

/// One `CHxSEL` value of a TIM channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimSelect {
    pub tim: u8,
    pub channel: u8,
    pub value: u8,
}

/// How a pad carries a signal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Use {
    /// Alternate output with this number.
    Output(u8),
    Input,
    Analog,
}

/// The spelling of the pad file for a pad name: `P0.5`, `P00_5` and `P00.5` are `P00.5`.
pub(crate) fn normal_pad_name(name: &str) -> Option<String> {
    let number = |digits: &str| {
        let plain = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
        plain.then(|| digits.parse::<u8>().ok()).flatten()
    };
    if let Some(digits) = name.strip_prefix("AN") {
        return number(digits).map(|n| format!("AN{n}"));
    }
    let (port, pin) = name.strip_prefix('P')?.split_once(['.', '_'])?;
    Some(format!("P{:02}.{}", number(port)?, number(pin)?))
}

impl Device {
    /// Parse and validate a device with its packages. All problems are returned.
    pub fn load(texts: DeviceTexts<'_>) -> Result<Self, DefinitionError> {
        let requests: RequestFile = parse(texts.requests)?;
        let silicon: DeviceFile = parse(texts.device)?;
        let mut problems = validate::requests(&requests, &silicon, texts.requests.file);
        let this = Self {
            silicon,
            requests: requests.request,
            pads: parse(texts.pads)?,
            packages: texts
                .packages
                .iter()
                .map(|t| parse(*t))
                .collect::<Result<_, _>>()?,
        };
        problems.extend(validate::device(&this, texts));
        if problems.is_empty() {
            Ok(this)
        } else {
            Err(DefinitionError::Invalid(problems))
        }
    }

    pub fn name(&self) -> &str {
        &self.silicon.name
    }

    /// A pad by port name (`P00.5`, `P0.5`, `P00_5`) or by analog name (`AN36`).
    pub fn pad(&self, name: &str) -> Option<&Pad> {
        let name = normal_pad_name(name)?;
        self.pads
            .pad
            .iter()
            .find(|p| p.name == name || p.analog_name.as_ref() == Some(&name))
    }

    /// The pads that carry a signal: `pads_with("ASCLIN0", "TX")`.
    pub fn pads_with<'a>(
        &'a self,
        module: &'a str,
        name: &'a str,
    ) -> impl Iterator<Item = (&'a Pad, Use)> {
        self.pads.pad.iter().flat_map(move |pad| {
            let out = pad.out.iter().map(|o| (&o.signal, Use::Output(o.alt)));
            out.chain(pad.inputs.iter().map(|s| (s, Use::Input)))
                .chain(pad.analog.iter().map(|s| (s, Use::Analog)))
                .filter(move |(s, _)| s.module == module && s.name == name)
                .map(move |(_, how)| (pad, how))
        })
    }

    pub fn peripheral(&self, name: &str) -> Option<&Peripheral> {
        self.silicon.peripheral.iter().find(|p| p.name == name)
    }

    /// The peripheral at an address and the offset in it.
    pub fn peripheral_at(&self, address: u32) -> Option<(&Peripheral, u32)> {
        self.silicon.peripheral.iter().find_map(|p| {
            let offset = address.checked_sub(p.base)?;
            (offset < p.size).then_some((p, offset))
        })
    }

    pub fn memory(&self, name: &str) -> Option<&Memory> {
        self.silicon.memory.iter().find(|m| m.name == name)
    }

    /// The memory at an address of any view, and the offset in it.
    pub fn memory_at(&self, address: u32) -> Option<(&Memory, u32)> {
        let mut memories = self.silicon.memory.iter();
        memories.find_map(|m| Some((m, m.offset(address)?)))
    }

    /// A service request node by the module and the line of `irq_line`.
    pub fn request(&self, module: &str, line: &str) -> Option<&Request> {
        let mut requests = self.requests.iter();
        requests.find(|r| r.module == module && r.line == line)
    }

    pub fn package(&self, name: &str) -> Option<&Package> {
        self.packages.iter().find(|p| p.package == name)
    }

    /// The parts with this name. `TC375` finds all TC375.
    pub fn variants<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Variant> {
        let variants = self.silicon.variant.iter();
        variants.filter(move |v| v.name.starts_with(name))
    }

    pub fn tout(&self, number: u16) -> Option<&Tout> {
        self.pads.tout.iter().find(|t| t.number == number)
    }

    pub fn tim(&self, tim: u8, channel: u8) -> Option<&Tim> {
        let mut channels = self.pads.tim.iter();
        channels.find(|t| t.tim == tim && t.channel == channel)
    }

    /// The TIM channels that a pad can feed.
    pub fn tims_of<'a>(&'a self, pad: &'a Pad) -> impl Iterator<Item = TimSelect> + 'a {
        self.pads.tim.iter().flat_map(move |t| {
            (0..).zip(&t.source).filter_map(move |(value, source)| {
                (*source == pad.name).then_some(TimSelect {
                    tim: t.tim,
                    channel: t.channel,
                    value,
                })
            })
        })
    }
}
