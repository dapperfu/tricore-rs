//! Every pad with its configuration, its electrical state and what hangs on it.

use crate::board::Board;
use crate::names;
use crate::quantity::volts;
use crate::wave::Level;
use periph_port::{Driver, PadType};
use sim_nets::{Drive, EndpointId, Logic, NetState, Node, Strength};
use sim_pads::{DriverMode, Lvds, PadKind, PadStatus, Pull};

/// What the port configuration makes of a pad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PadMode {
    Input,
    PushPull,
    OpenDrain,
    /// The digital buffers are off or do not exist.
    Analog,
    LvdsOutput,
    LvdsInput,
}

impl PadMode {
    pub fn is_output(self) -> bool {
        matches!(self, Self::PushPull | Self::OpenDrain | Self::LvdsOutput)
    }
    pub fn text(self) -> &'static str {
        match self {
            PadMode::Input => "input",
            PadMode::PushPull => "push-pull",
            PadMode::OpenDrain => "open drain",
            PadMode::Analog => "analog",
            PadMode::LvdsOutput => "LVDS output",
            PadMode::LvdsInput => "LVDS input",
        }
    }
}

/// One line of the pad table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PadRow {
    pub pad: String,
    /// Pin or ball of the package.
    pub pin: Option<String>,
    pub mode: PadMode,
    /// The pull inside the pad, `Some(true)` for up.
    pub pull: Option<bool>,
    /// `GPIO`, `ALT2 ASCLIN0.TX`, or the channel of an analog pad. Empty for an input.
    pub function: String,
    /// The timer channel behind a `GTM.TOUT`.
    pub timer: Option<String>,
    /// Driver setting of an output.
    pub strength: Option<&'static str>,
    /// What the chip puts on the net: `high`, `low`, `-`, or a voltage.
    pub drives: String,
    pub net: Level,
    /// What the input buffer shows to the chip.
    pub reads: Logic,
    /// The voltage behind the analog switch.
    pub microvolts: Option<i64>,
    /// Drivers other than this pad that decide or dispute the level.
    pub from: Vec<String>,
    /// Anything that deserves attention.
    pub problems: Vec<String>,
    /// Names on the board.
    pub labels: Vec<String>,
    /// Signals that this pad can feed into the chip.
    pub inputs: Vec<String>,
    /// The firmware changed the configuration since the reset.
    pub configured: bool,
}

/// Drivers of one net.
#[derive(Default)]
struct Drivers {
    others: Vec<String>,
    /// All of them with their levels, if they fight.
    fight: Vec<String>,
}

impl Board {
    /// Purpose: Show for every pad why it has its level: the configuration, the signal behind it,
    /// the other drivers of its net, and conflicts.
    /// Requirements: None
    /// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
    pub fn pad_table(&self) -> Vec<PadRow> {
        self.mcu().pads().filter_map(|p| self.pad_row(p)).collect()
    }

    /// `None` for a pad that the device does not have or the package does not bond.
    pub fn pad_row(&self, pad: &str) -> Option<PadRow> {
        let status = self.mcu().pad(pad)?;
        if status.kind == PadKind::Unbonded {
            return None;
        }
        let definition = self.device().pad(pad);
        let package = self.package().and_then(|p| self.device().package(p));
        let analog = definition.is_some_and(|d| d.kind == sim_definition::PadKind::Analog);
        let mode = if analog {
            PadMode::Analog
        } else {
            mode(&status)
        };
        let config = status.config;
        let drivers = self.drivers(pad, status.net);
        let inputs = definition
            .into_iter()
            .flat_map(|d| d.inputs.iter().chain(&d.analog));
        let single = matches!(mode, PadMode::PushPull | PadMode::OpenDrain);
        Some(PadRow {
            pad: pad.to_owned(),
            pin: package.and_then(|p| p.pin_of(pad)).map(str::to_owned),
            mode,
            pull: (config.pull_enable && mode != PadMode::Analog)
                .then_some(config.pull == Pull::Up),
            function: self.function(pad, mode, config.select),
            timer: self.timer(pad, config.select).filter(|_| mode.is_output()),
            strength: definition
                .filter(|_| single)
                .and_then(|d| driver(d.buffer.as_deref()?, config.drive_strength)),
            drives: drive_text(status.drive),
            net: status.net.into(),
            reads: status.level,
            microvolts: status.analog,
            problems: problems(&status, mode, &drivers.fight),
            from: drivers.others,
            labels: self
                .definition()
                .map_or_else(Vec::new, |b| names::labels(b, pad)),
            inputs: inputs.map(ToString::to_string).collect(),
            configured: self.after_reset(pad).is_some_and(|r| *r != config),
        })
    }

    fn function(&self, pad: &str, mode: PadMode, select: u8) -> String {
        let definition = self.device().pad(pad);
        if !mode.is_output() {
            let channels = definition.map_or(&[][..], |p| &p.analog);
            // Most firmware uses the EVADC. The details show the other channels.
            let evadc = channels.iter().find(|c| c.module == "EVADC");
            let channel = evadc.or(channels.first());
            let channel = channel.filter(|_| mode == PadMode::Analog);
            return channel.map_or_else(String::new, ToString::to_string);
        }
        let signals: Vec<String> = match definition {
            // ESR0 and ESR1 have no port.
            None => return format!("SCU.{pad}"),
            _ if select == 0 => return "GPIO".to_owned(),
            Some(p) => p.alt(select).map(ToString::to_string).collect(),
        };
        match (signals.is_empty(), select) {
            (false, _) => format!("ALT{select} {}", signals.join("/")),
            (true, 8) => "module control".to_owned(),
            (true, _) => format!("ALT{select} reserved"),
        }
    }

    /// The channel that `GTM_TOUTSEL` connects to a timer output.
    ///
    /// Reference: iLLD BaseSw/Infra/Sfr/TC37x/IfxGtm_regdef.h, Ifx_GTM_TOUTSEL_Bits
    fn timer(&self, pad: &str, select: u8) -> Option<String> {
        const TOUTSEL0: u32 = 0x9_FD60;
        let mut signals = self.device().pad(pad)?.alt(select);
        let number: u16 = signals.find_map(|s| s.name.strip_prefix("TOUT")?.parse().ok())?;
        let base = self.device().peripheral("GTM")?.base;
        let mut word = [0; 4];
        let address = base + TOUTSEL0 + u32::from(number / 8) * 4;
        if !self.mcu().peek(0, address, &mut word) {
            return None;
        }
        let value = u32::from_le_bytes(word) >> (4 * (number % 8)) & 0xF;
        let sources = &self.device().tout(number)?.source;
        let source = sources.get(value as usize).or(sources.last())?;
        (source != "-").then(|| source.clone())
    }

    /// The drivers with the strength that decides, on all nets that are joined to this one.
    fn drivers(&self, pad: &str, state: NetState) -> Drivers {
        let graph = self.mcu().fabric().nets();
        let Some(net) = self.net_id(pad) else {
            return Drivers::default();
        };
        let nets = graph.joined_nets(net);
        let mut out = Drivers::default();
        for end in nets.iter().flat_map(|n| graph.observers(Node::Net(*n))) {
            let Some(Drive::Active { level, strength }) = graph.effective_drive(end) else {
                continue;
            };
            let name = self
                .driver_name(end)
                .filter(|_| Some(strength) == state.strength);
            if let Some(name) = name {
                out.fight.push(format!("{name} {}", level_text(level)));
                out.others.extend((name != pad).then_some(name));
            }
        }
        for (_, fault) in graph.faults() {
            if let sim_nets::Fault::StuckNet { net, high } = fault
                && nets.contains(&net)
            {
                let rail = if high { "short to VDD" } else { "short to GND" };
                out.others.push(rail.to_owned());
                out.fight.push(rail.to_owned());
            }
        }
        if !state.contention {
            out.fight.clear();
        }
        out
    }

    /// The pad, or the part as the board names it.
    fn driver_name(&self, end: EndpointId) -> Option<String> {
        let name = self.mcu().fabric().nets().endpoint_name(end)?;
        Some(match name.strip_suffix(":pad") {
            Some(net) => self.pad_of_net(net).to_owned(),
            None => name.split(':').next().unwrap_or(name).to_owned(),
        })
    }
}

fn mode(status: &PadStatus) -> PadMode {
    let c = &status.config;
    let output = status.kind == PadKind::Drivable && c.output_enable;
    match (c.lvds, c.mode) {
        (Lvds::Transmit { .. }, _) => PadMode::LvdsOutput,
        (Lvds::Receive { .. }, _) => PadMode::LvdsInput,
        (_, DriverMode::PushPull) if output => PadMode::PushPull,
        (_, DriverMode::OpenDrain) if output => PadMode::OpenDrain,
        _ if c.input_enable => PadMode::Input,
        _ => PadMode::Analog,
    }
}

fn driver(buffer: &str, setting: u8) -> Option<&'static str> {
    let pad = match buffer.split('+').next()? {
        "SLOW" => PadType::Slow,
        "FAST" => PadType::Fast,
        "RFAST" | "RGMII" => PadType::RFast,
        _ => return None,
    };
    Some(match pad.driver(setting) {
        Some(Driver::StrongSharp) => "strong, sharp",
        Some(Driver::StrongMedium) => "strong, medium",
        Some(Driver::Medium) => "medium",
        Some(Driver::Rgmii) => "RGMII",
        None => "reserved",
    })
}

fn level_text(level: sim_nets::Level) -> String {
    match level {
        sim_nets::Level::Low => "low".to_owned(),
        sim_nets::Level::High => "high".to_owned(),
        sim_nets::Level::Unknown => "unknown".to_owned(),
        sim_nets::Level::Analog(uv) => volts(uv),
    }
}

fn drive_text(drive: Drive) -> String {
    match drive {
        Drive::Released => "-".to_owned(),
        Drive::Active { level, strength } => {
            let weak = if strength == Strength::Weak {
                "weak "
            } else {
                ""
            };
            format!("{weak}{}", level_text(level))
        }
    }
}

fn problems(status: &PadStatus, mode: PadMode, fight: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if !fight.is_empty() {
        out.push(format!("conflict: {}", fight.join(", ")));
    }
    if mode.is_output() && status.source.is_none() {
        out.push("no signal behind the selected function".to_owned());
    }
    if mode == PadMode::OpenDrain && status.net.strength.is_none() {
        out.push("open drain without a pull-up".to_owned());
    }
    let wanted = match status.drive {
        Drive::Active {
            level,
            strength: Strength::Strong,
        } => match level {
            sim_nets::Level::Low => Some(Logic::Low),
            sim_nets::Level::High => Some(Logic::High),
            _ => None,
        },
        _ => None,
    };
    if let (Some(wanted), Some(net)) = (wanted, status.net.digital())
        && net.known().is_some()
        && net != wanted
    {
        out.push("the net does not follow the output".to_owned());
    }
    out
}
