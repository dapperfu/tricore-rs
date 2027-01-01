//! Numbering and names of ports, service requests and trigger signals.
//!
//! - Analog inputs: `G<g>CH<c>` and `FC<n>CH0`, as in the iLLD pin map.
//! - Digital outputs: `EMUX<i><bit>` of external multiplexer interface 0 and 1, and `FC<n>BFLOUT`.
//! - Service requests: `G<g>SR<n>`, `C<k>SR<n>` of the common groups and `FC<n>`. The iLLD
//!   spelling `CG<k>SR<n>` and `FC<n>SR0` is accepted too.
//! - Trigger sinks: [`group_gate`], [`group_trigger`] and [`fast_trigger`], with the input number
//!   of the connectivity tables (A is 0, P is 15).
//! - Trigger sources: [`common_boundary_flag`].
use sim_periph::{IrqLine, Port};

const CHANNELS: u16 = 32;
const FAST: u16 = 12 * CHANNELS;
const EMUX: u16 = FAST + 16;
const FLAGS: u16 = EMUX + 8;

/// Analog input `channel` of `group`.
pub const fn group_input(group: u8, channel: u8) -> Port {
    Port(group as u16 * CHANNELS + channel as u16)
}
/// Analog input of fast compare channel `n`.
pub const fn fast_input(n: u8) -> Port {
    Port(FAST + n as u16)
}
/// Select line `bit` of external multiplexer interface `interface`.
pub const fn emux_output(interface: u8, bit: u8) -> Port {
    Port(EMUX + interface as u16 * 4 + bit as u16)
}
/// Boundary flag output of fast compare channel `n`.
pub const fn flag_output(n: u8) -> Port {
    Port(FLAGS + n as u16)
}

/// Service request `n` of `group`.
pub const fn group_request(group: u8, n: u8) -> IrqLine {
    IrqLine(group as u16 * 4 + n as u16)
}
/// Shared service request `n` of common group 0 or 1.
pub const fn common_request(common: u8, n: u8) -> IrqLine {
    IrqLine(48 + common as u16 * 4 + n as u16)
}
/// Service request of fast compare channel `n`.
pub const fn fast_request(n: u8) -> IrqLine {
    IrqLine(56 + n as u16)
}

/// Sink of gate input GxREQGT A to P.
pub const fn group_gate(group: u8, input: u8) -> u16 {
    group as u16 * 32 + input as u16
}
/// Sink of trigger input GxREQTR A to P. Inputs M, N, O and P are driven inside the module.
pub const fn group_trigger(group: u8, input: u8) -> u16 {
    group as u16 * 32 + 16 + input as u16
}
/// Sink of trigger input FCnREQTR A to P.
pub const fn fast_trigger(n: u8, input: u8) -> u16 {
    12 * 32 + n as u16 * 16 + input as u16
}
/// Source of CBFLOUT0 to CBFLOUT3.
pub const fn common_boundary_flag(n: u8) -> u16 {
    n as u16
}

/// What a trigger sink belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sink {
    Gate { group: u8, input: u8 },
    Trigger { group: u8, input: u8 },
    Fast { n: u8, input: u8 },
}

pub fn sink(number: u16) -> Option<Sink> {
    let input = (number % 16) as u8;
    match number {
        0..384 if number % 32 < 16 => Some(Sink::Gate {
            group: (number / 32) as u8,
            input,
        }),
        0..384 => Some(Sink::Trigger {
            group: (number / 32) as u8,
            input,
        }),
        384..512 => Some(Sink::Fast {
            n: ((number - 384) / 16) as u8,
            input,
        }),
        _ => None,
    }
}

/// The group and channel, or the fast compare channel, of an analog input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    Group { group: u8, channel: u8 },
    Fast(u8),
}

pub fn input(port: Port) -> Option<Input> {
    match port.0 {
        p @ 0..FAST => Some(Input::Group {
            group: (p / CHANNELS) as u8,
            channel: (p % CHANNELS) as u8,
        }),
        p @ FAST..EMUX => Some(Input::Fast((p - FAST) as u8)),
        _ => None,
    }
}

/// The name of an analog input.
pub fn port_name(port: Port) -> Option<String> {
    Some(match input(port)? {
        Input::Group { group, channel } => format!("G{group}CH{channel}"),
        Input::Fast(n) => format!("FC{n}CH0"),
    })
}

/// `<number><separator><number>` with canonical decimal numbers.
fn pair(text: &str, separator: &str) -> Option<(u8, u8)> {
    let (a, b) = text.split_once(separator)?;
    Some((number(a)?, number(b)?))
}
fn number(text: &str) -> Option<u8> {
    let canonical =
        text.bytes().all(|b| b.is_ascii_digit()) && !(text.len() > 1 && text.starts_with('0'));
    canonical.then(|| text.parse().ok()).flatten()
}

/// A parsed port name. Whether the device has it is for the caller to check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortName {
    Input(Input),
    Emux(u8, u8),
    Flag(u8),
}

impl PortName {
    pub fn parse(name: &str) -> Option<Self> {
        if let Some(rest) = name.strip_prefix('G') {
            let (group, channel) = pair(rest, "CH")?;
            return Some(PortName::Input(Input::Group { group, channel }));
        }
        if let Some(rest) = name.strip_prefix("FC") {
            if let Some(n) = rest.strip_suffix("CH0") {
                return Some(PortName::Input(Input::Fast(number(n)?)));
            }
            return Some(PortName::Flag(number(rest.strip_suffix("BFLOUT")?)?));
        }
        match name.strip_prefix("EMUX")?.as_bytes() {
            [i @ b'0'..=b'1', b @ b'0'..=b'2'] => Some(PortName::Emux(i - b'0', b - b'0')),
            _ => None,
        }
    }
}

/// A parsed service request name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Group(u8, u8),
    Common(u8, u8),
    Fast(u8),
}

impl Request {
    pub fn parse(name: &str) -> Option<Self> {
        if let Some(rest) = name.strip_prefix("FC") {
            return number(rest.strip_suffix("SR0").unwrap_or(rest)).map(Request::Fast);
        }
        let (kind, rest) = match name.strip_prefix("CG").or_else(|| name.strip_prefix('C')) {
            Some(rest) => (Request::Common as fn(u8, u8) -> Self, rest),
            None => (
                Request::Group as fn(u8, u8) -> Self,
                name.strip_prefix('G')?,
            ),
        };
        let (unit, line) = pair(rest, "SR")?;
        (line < 4).then(|| kind(unit, line))
    }
    pub fn line(self) -> IrqLine {
        match self {
            Request::Group(g, n) => group_request(g, n),
            Request::Common(k, n) => common_request(k, n),
            Request::Fast(n) => fast_request(n),
        }
    }
}
