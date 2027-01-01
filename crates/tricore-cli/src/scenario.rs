//! Scenario files: firmware, steps in time and expectations.

use serde::{Deserialize, Deserializer, de::Error};
use sim_board::quantity::{parse_hertz, parse_time, parse_volts};
use sim_board::{Action, CanFrame, Level, PadFault, Stimulus, parse_frame};
use sim_kernel::SimTime;
use std::path::PathBuf;

/// The whole file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    /// Relative to the scenario file.
    pub firmware: PathBuf,
    pub board: Option<String>,
    pub device: Option<String>,
    /// End of the run.
    #[serde(deserialize_with = "time")]
    pub time: SimTime,
    #[serde(default)]
    pub boot_header: bool,
    #[serde(default)]
    pub allow_unsupported: bool,
    #[serde(default, deserialize_with = "maybe_hertz")]
    pub baud: Option<u64>,
    /// Pairs of `TX` and `RX` pads.
    #[serde(default)]
    pub terminals: Vec<(String, String)>,
    /// Pairs of `TXD` and `RXD` pads.
    #[serde(default)]
    pub transceivers: Vec<(String, String)>,
    /// As the option `--can-rate`, for the network of the board.
    pub can: Option<String>,
    #[serde(default)]
    pub unplug: Vec<String>,
    #[serde(default)]
    pub wires: Vec<(String, String)>,
    #[serde(default)]
    pub step: Vec<Step>,
    #[serde(default)]
    pub expect: Vec<Expect>,
}

/// One action. Exactly one of the keys apart from `at`, `to` and `kind`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    #[serde(default, deserialize_with = "time")]
    at: SimTime,
    press: Option<String>,
    release: Option<String>,
    set: Option<String>,
    /// Value of `set`.
    #[serde(default, deserialize_with = "parsed")]
    to: Option<Stimulus>,
    fault: Option<String>,
    /// Kind of `fault`.
    #[serde(default, deserialize_with = "parsed")]
    kind: Option<PadFault>,
    repair: Option<String>,
    connect: Option<(String, String)>,
    disconnect: Option<(String, String)>,
    uart: Option<String>,
    can: Option<String>,
    #[serde(default)]
    reset: bool,
}

impl Step {
    pub fn action(&self) -> Result<(SimTime, Action), String> {
        let mut all: Vec<Action> = Vec::new();
        all.extend(self.press.clone().map(Action::Press));
        all.extend(self.release.clone().map(Action::Release));
        all.extend(self.repair.clone().map(Action::Repair));
        all.extend(self.uart.clone().map(|t| Action::Uart(t.into_bytes())));
        all.extend(self.reset.then_some(Action::Reset));
        for (pair, closed) in [(&self.connect, true), (&self.disconnect, false)] {
            let pair = pair.clone();
            all.extend(pair.map(|(a, b)| Action::Wire(a, b, closed)));
        }
        if let Some(frame) = &self.can {
            all.push(Action::Can(None, parse_frame(frame)?));
        }
        match (&self.set, self.to) {
            (Some(pad), Some(to)) => all.push(Action::Set(pad.clone(), to)),
            (None, None) => {}
            _ => return Err("`set` and `to` belong together".to_owned()),
        }
        match (&self.fault, &self.kind) {
            (Some(pad), Some(kind)) => all.push(Action::Fault(pad.clone(), kind.clone())),
            (None, None) => {}
            _ => return Err("`fault` and `kind` belong together".to_owned()),
        }
        match (all.pop(), all.is_empty()) {
            (Some(action), true) => Ok((self.at, action)),
            (Some(_), false) => Err("a step has one action".to_owned()),
            (None, _) => Err("a step without an action".to_owned()),
        }
    }
}

/// One expectation. Every key that is given must hold.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    /// When `level`, `mode`, `pull`, `function`, `state`, `value` are looked at. Default: the end.
    #[serde(default, deserialize_with = "maybe_time")]
    pub at: Option<SimTime>,
    /// Window of `frequency`, `duty`, `edges` and `steady`. Default: the whole run.
    #[serde(default, deserialize_with = "maybe_time")]
    pub from: Option<SimTime>,
    #[serde(default, deserialize_with = "maybe_time")]
    pub to: Option<SimTime>,

    pub pad: Option<String>,
    #[serde(default, deserialize_with = "level")]
    pub level: Option<Level>,
    /// `input`, `push-pull`, `open drain`, `analog`.
    pub mode: Option<String>,
    /// `up`, `down` or `none`.
    pub pull: Option<String>,
    /// Start of the function in the pad table, such as `GPIO` or `ALT2 ASCLIN0.TX`.
    pub function: Option<String>,
    #[serde(default, deserialize_with = "maybe_hertz")]
    pub frequency: Option<u64>,
    /// Percent of the period at high level.
    pub duty: Option<f64>,
    /// Permitted deviation of `frequency` in percent, and of `duty` in points. Default: 1.
    pub tolerance: Option<f64>,
    /// Number of edges between low and high.
    pub edges: Option<usize>,
    /// The level never changes.
    #[serde(default)]
    pub steady: bool,

    pub led: Option<String>,
    /// `on`, `off` or `unknown`.
    pub state: Option<String>,

    /// Text that the chip sent.
    pub uart: Option<String>,
    /// A frame that the node of the user received.
    pub can: Option<String>,

    /// A variable of the firmware.
    pub symbol: Option<String>,
    pub value: Option<u32>,
    /// Bytes of the variable: 1, 2 or 4. Default: its size, or 4.
    pub size: Option<u32>,
    /// Core whose view of the memory is read. Default: 0.
    pub core: Option<usize>,

    /// Number of traps during the run.
    pub traps: Option<u64>,
}

impl Expect {
    pub fn windowed(&self) -> bool {
        self.frequency.is_some() || self.duty.is_some() || self.edges.is_some() || self.steady
    }
    /// Looks at the state of a pad at one moment.
    pub fn momentary(&self) -> bool {
        let text = [&self.mode, &self.pull, &self.function];
        self.level.is_some() || text.iter().any(|t| t.is_some())
    }
    pub fn frame(&self) -> Result<Option<CanFrame>, String> {
        self.can.as_deref().map(parse_frame).transpose()
    }
    /// Refuses an expectation that would hold without looking at anything.
    pub fn check(&self) -> Result<(), String> {
        let pad = self.windowed() || self.momentary();
        if pad != self.pad.is_some() {
            return Err("`pad` needs a property to look at, and the other way round".to_owned());
        }
        if self.led.is_some() != self.state.is_some() {
            return Err("`led` and `state` belong together".to_owned());
        }
        if self.symbol.is_some() != self.value.is_some() {
            return Err("`symbol` and `value` belong together".to_owned());
        }
        if (self.from.is_some() || self.to.is_some()) && !self.windowed() {
            return Err("`from` and `to` belong to frequency, duty, edges or steady".to_owned());
        }
        let others = self.uart.is_some() || self.can.is_some() || self.traps.is_some();
        if !pad && self.led.is_none() && self.symbol.is_none() && !others {
            return Err("an expectation without a subject".to_owned());
        }
        self.frame().map(|_| ())
    }
}

fn read<'de, D: Deserializer<'de>, T>(
    d: D,
    what: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<T, D::Error> {
    let text = String::deserialize(d)?;
    parse(&text).ok_or_else(|| D::Error::custom(format!("`{text}` is not {what}")))
}

fn time<'de, D: Deserializer<'de>>(d: D) -> Result<SimTime, D::Error> {
    read(d, "a time such as 1.5ms", parse_time)
}
fn maybe_time<'de, D: Deserializer<'de>>(d: D) -> Result<Option<SimTime>, D::Error> {
    time(d).map(Some)
}
fn maybe_hertz<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    read(d, "a frequency such as 1kHz", parse_hertz).map(Some)
}
fn parsed<'de, D: Deserializer<'de>, T: std::str::FromStr<Err = String>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    let text = String::deserialize(d)?;
    text.parse().map(Some).map_err(D::Error::custom)
}
fn level<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Level>, D::Error> {
    let parse = |text: &str| {
        Some(match text {
            "low" => Level::Low,
            "high" => Level::High,
            "floating" => Level::HighZ,
            "unknown" => Level::Unknown,
            "contention" => Level::Contention,
            _ => Level::Analog(parse_volts(text)?),
        })
    };
    read(
        d,
        "low, high, floating, unknown, contention or a voltage",
        parse,
    )
    .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_has_one_action() {
        let step = |text: &str| {
            let step: Step = toml::from_str(text).map_err(|e| e.to_string())?;
            step.action()
        };
        assert_eq!(
            step("at = \"5ms\"\nset = \"P00.7\"\nto = \"0\""),
            Ok((
                SimTime(5_000_000_000),
                Action::Set("P00.7".into(), Stimulus::Low)
            ))
        );
        for wrong in [
            "",
            "set = \"P00.7\"",
            "press = \"A\"\nrelease = \"A\"",
            "fault = \"P00.5\"\nkind = \"gone\"",
            "at = \"5\"\nreset = true",
            "can = \"xyz\"",
            "jump = 1",
        ] {
            assert!(step(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn an_expectation_must_look_at_something() {
        let check = |text: &str| toml::from_str::<Expect>(text).unwrap().check();
        assert_eq!(check("pad = \"P00.5\"\nlevel = \"low\""), Ok(()));
        assert_eq!(check("traps = 0"), Ok(()));
        for wrong in [
            "",
            "at = \"5ms\"",
            "pad = \"P00.5\"",
            "level = \"low\"",
            "led = \"LED1\"",
            "symbol = \"x\"",
            "from = \"1ms\"\ntraps = 0",
        ] {
            assert!(check(wrong).is_err(), "{wrong}");
        }
    }
}
