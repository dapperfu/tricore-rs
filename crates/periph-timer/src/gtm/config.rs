//! What differs between the devices: module counts, reset values and pin connections.
use sim_periph::Port;

/// A device family member with its own GTM configuration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GtmDevice {
    Tc33x,
    Tc36x,
    Tc37x,
    Tc38x,
    Tc39x,
}

pub struct Config {
    /// GTM_REV, where the appendix gives it.
    pub revision: Option<u32>,
    pub toms: usize,
    pub atoms: usize,
    pub tims: usize,
    /// Number of CDTM instances with DTM0 and DTM1, which follow TOM channels 0 to 7.
    pub tom_dtms: usize,
    /// Number of CDTM instances with DTM4 and DTM5, which follow an ATOM.
    pub atom_dtms: usize,
    /// CCMi_CFG reset values, one for each cluster.
    pub clusters: &'static [u32],
    pub tbu_channels: usize,
    connections: &'static str,
}

/// TOM channels of one TOM, and ATOM or TIM channels of one ATOM or TIM.
pub const TOM_CHANNELS: usize = 16;
pub const ATOM_CHANNELS: usize = 8;
pub const TIM_CHANNELS: usize = 8;

// Appendix TC33x/TC32x tables 202 to 204, TC36x tables 215 to 217, TC37x tables 228 to 230,
// TC38x tables 279 to 281, TC39x tables 327 to 329.
static TC33X: Config = Config {
    revision: Some(0x3103_15BB),
    toms: 2,
    atoms: 1,
    tims: 2,
    tom_dtms: 2,
    atom_dtms: 1,
    clusters: &[131_111, 131_203],
    tbu_channels: 3,
    connections: include_str!("tables/tc33x.txt"),
};
static TC36X: Config = Config {
    revision: Some(0x3123_15BD),
    toms: 2,
    atoms: 4,
    tims: 3,
    tom_dtms: 2,
    atom_dtms: 4,
    clusters: &[131_199, 131_215, 131_085, 131_076],
    tbu_channels: 4,
    connections: include_str!("tables/tc36x.txt"),
};
static TC37X: Config = Config {
    revision: Some(0x3133_15B9),
    toms: 3,
    atoms: 6,
    tims: 6,
    tom_dtms: 3,
    atom_dtms: 5,
    clusters: &[131_199, 131_215, 131_087, 131_085, 131_085, 131_077],
    tbu_channels: 4,
    connections: include_str!("tables/tc37x.txt"),
};
static TC38X: Config = Config {
    revision: Some(0x3143_15B6),
    toms: 5,
    atoms: 9,
    tims: 7,
    tom_dtms: 4,
    atom_dtms: 6,
    clusters: &[
        131_199, 131_279, 131_087, 131_087, 131_087, 131_085, 131_085, 131_076, 131_076,
    ],
    tbu_channels: 4,
    connections: include_str!("tables/tc38x.txt"),
};
static TC39X: Config = Config {
    revision: None,
    toms: 6,
    atoms: 12,
    tims: 8,
    tom_dtms: 5,
    atom_dtms: 7,
    clusters: &[
        131_199, 131_279, 131_151, 131_087, 131_087, 131_087, 131_085, 131_085, 131_084, 131_084,
        131_076, 131_076,
    ],
    tbu_channels: 4,
    connections: include_str!("tables/tc39x.txt"),
};

impl GtmDevice {
    pub fn config(self) -> &'static Config {
        match self {
            GtmDevice::Tc33x => &TC33X,
            GtmDevice::Tc36x => &TC36X,
            GtmDevice::Tc37x => &TC37X,
            GtmDevice::Tc38x => &TC38X,
            GtmDevice::Tc39x => &TC39X,
        }
    }
}

impl Config {
    /// Output channels are numbered over all TOMs first, then over all ATOMs.
    pub fn tom_channels(&self) -> usize {
        self.toms * TOM_CHANNELS
    }
    pub fn output_channels(&self) -> usize {
        self.tom_channels() + self.atoms * ATOM_CHANNELS
    }
    pub fn output_channel(&self, atom: bool, module: usize, channel: usize) -> Option<usize> {
        let (modules, channels, first) = if atom {
            (self.atoms, ATOM_CHANNELS, self.tom_channels())
        } else {
            (self.toms, TOM_CHANNELS, 0)
        };
        (module < modules && channel < channels).then(|| first + module * channels + channel)
    }
}

/// One choice of an output multiplexer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// Output `channel`, or its second output (`_N`).
    Output {
        channel: u16,
        second: bool,
    },
    /// Constant low ("No trigger").
    Low,
    Reserved,
}

/// A 16 to 1 multiplexer. Values past the last listed one act like the last listed one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mux<T>(Vec<T>);

impl<T> Default for Mux<T> {
    fn default() -> Self {
        Mux(Vec::new())
    }
}

impl<T: Copy> Mux<T> {
    pub fn select(&self, value: u32) -> Option<T> {
        self.0.get(value as usize).or(self.0.last()).copied()
    }
}

/// The multiplexers between the GTM and the device.
///
/// Reference: device appendices, sections "Port to GTM Connections", "GTM to Port Connections"
/// and "GTM to EVADC Connections". The text files are extracted from them.
pub struct Connections {
    /// Index: TOUT number. `None` where the device has no such output.
    pub tout: Vec<Option<Mux<Source>>>,
    /// Index: TIM number * 8 + channel. The choices are indices of `inputs`.
    pub tin: Vec<Mux<Option<u16>>>,
    /// Index: trigger number * 12 + bit.
    pub adc: Vec<Mux<Source>>,
    /// Names of the inputs: pads such as `P02.0`, and signals of other modules.
    pub inputs: Vec<String>,
    /// TIN number of pads, which is the TOUT number of the same pad.
    pins: Vec<(String, u16)>,
}

const ADC_BITS: usize = 12;

fn source(config: &Config, word: &str) -> Source {
    if word == "0" {
        return Source::Low;
    }
    let parse = || {
        let (atom, rest) = match word.strip_prefix("ATOM") {
            Some(rest) => (true, rest),
            None => (false, word.strip_prefix("TOM")?),
        };
        let (rest, second) = match rest.strip_suffix('N') {
            Some(rest) => (rest, true),
            None => (rest, false),
        };
        let (module, channel) = rest.split_once('_')?;
        let channel = config.output_channel(atom, module.parse().ok()?, channel.parse().ok()?)?;
        Some(Source::Output {
            channel: channel as u16,
            second,
        })
    };
    parse().unwrap_or(Source::Reserved)
}

/// `a.b` as `a * per + b`.
fn pair(key: &str, per: usize) -> Option<usize> {
    let (a, b) = key.split_once('.')?;
    Some(a.parse::<usize>().ok()? * per + b.parse::<usize>().ok()?)
}

fn put<T>(list: &mut Vec<T>, index: usize, value: T, empty: impl Fn() -> T) {
    if list.len() <= index {
        list.resize_with(index + 1, empty);
    }
    list[index] = value;
}

impl Connections {
    pub fn of(config: &Config) -> Self {
        let mut c = Connections {
            tout: Vec::new(),
            tin: Vec::new(),
            adc: Vec::new(),
            inputs: Vec::new(),
            pins: Vec::new(),
        };
        for line in config.connections.lines() {
            c.add(config, line);
        }
        c
    }
    /// Lines that do not parse are comments.
    fn add(&mut self, config: &Config, line: &str) -> Option<()> {
        let (head, list) = line.split_once(": ")?;
        let (kind, key) = head.split_once(' ')?;
        let sources = || Mux(list.split(' ').map(|w| source(config, w)).collect());
        match kind {
            "pin" => self.pins.push((key.into(), list.parse().ok()?)),
            "tout" => {
                let used = list.split(' ').any(|w| w != "-");
                put(
                    &mut self.tout,
                    key.parse().ok()?,
                    used.then(sources),
                    || None,
                );
            }
            "adc" => put(&mut self.adc, pair(key, ADC_BITS)?, sources(), Mux::default),
            "tin" => {
                let choices = list.split(' ').map(|w| self.input_index(w)).collect();
                put(
                    &mut self.tin,
                    pair(key, TIM_CHANNELS)?,
                    Mux(choices),
                    Mux::default,
                );
            }
            _ => {}
        }
        Some(())
    }
    fn input_index(&mut self, name: &str) -> Option<u16> {
        if name == "-" {
            return None;
        }
        let at = self.inputs.iter().position(|n| n == name);
        Some(at.unwrap_or_else(|| {
            self.inputs.push(name.into());
            self.inputs.len() - 1
        }) as u16)
    }
    /// `TIN<n>`, a pad name or the name of an internal signal.
    fn input(&self, name: &str) -> Option<usize> {
        let pad = name
            .strip_prefix("TIN")
            .and_then(|n| n.parse::<u16>().ok())
            .and_then(|n| self.pins.iter().find(|(_, m)| *m == n));
        let name = pad.map_or(name, |(pad, _)| pad);
        self.inputs.iter().position(|n| n == name)
    }
    pub fn port(&self, name: &str) -> Option<Port> {
        if let Some(n) = name.strip_prefix("TOUT") {
            let n: usize = n.parse().ok()?;
            self.tout.get(n)?.as_ref()?;
            return Some(tout_port(n));
        }
        self.input(name).map(|n| Port(FIRST_INPUT + n as u16))
    }
}

/// Port numbers: TOUTn is n, inputs follow from here in the order of `Connections::inputs`.
pub const FIRST_INPUT: u16 = 0x400;

pub fn tout_port(n: usize) -> Port {
    Port(n as u16)
}
