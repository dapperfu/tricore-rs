//! CAN networks that are linked to interfaces of the host, and the pace of real time.

use crate::args::{Args, Opt, many, opt, wrong};
use crate::exit::{Result, load, say, usage};
use crate::session::{can_node, network};
use serde_json::{Value, json};
use sim_board::{Board, CanNode};
use sim_native::{CanBridge, CanStats, HostCan, SocketCan, WallClock, replay};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, BufReader, ErrorKind, Write};
use std::sync::Arc;
use std::time::Duration;

/// Names and meaning as in e200-sim.
pub const LIVE: &[Opt] = &[
    many(
        "can",
        "NET=INTERFACE",
        "Link a CAN network to a SocketCAN interface, such as CAN=vcan0.",
    ),
    opt(
        "can-host",
        "NET=INTERFACE,..",
        "The same for all networks of the board at once.",
    ),
    opt(
        "allow-physical-can",
        "",
        "Permit interfaces of real buses. Frames then reach real devices.",
    ),
    opt(
        "can-record",
        "FILE",
        "Write the frames from the host to FILE, which must not exist.",
    ),
    opt(
        "can-replay",
        "FILE",
        "Repeat a recording instead of a link to the host.",
    ),
    opt(
        "pace",
        "wall|fast",
        "Keep to real time or not. Default: wall with a live interface.",
    ),
];

/// What a linked network has without --can-rate.
const USUAL: CanNode = CanNode {
    bit_rate: 500_000,
    data_rate: Some(2_000_000),
    silent: false,
    crowd: false,
};

/// Frames of both sides are exchanged after each stretch of this length.
const SLICE: u64 = 1_000_000_000;
/// How often the last frames are offered to a busy interface, with a pause of a millisecond.
const LAST_TRIES: u32 = 100;

struct Link {
    network: String,
    interface: String,
    bridge: CanBridge<SocketCan>,
    /// The next report comes at this number of problems.
    threshold: u64,
    shown: u64,
}

/// Purpose: Run a board together with CAN networks of the host.
/// Rationale: All host access lies between slices of a run, so a recording repeats it exactly.
/// Requirements: None
/// Plans: 36@plans/20270101_023010_examples-gcc-socketcan-dbc.md
#[derive(Default)]
pub struct Live {
    links: Vec<Link>,
    clock: Option<WallClock>,
    /// Lost time in milliseconds at which the next report comes.
    late: u64,
}

/// The pairs of --can and --can-host.
fn wanted(args: &Args, board: &Board) -> Result<BTreeMap<String, String>> {
    let (each, all) = (args.flag("can"), args.get("can-host"));
    if each && all.is_some() {
        return Err(usage("give --can or --can-host, not both"));
    }
    let name = if each { "can" } else { "can-host" };
    let known = board.can_networks();
    let mut out = BTreeMap::new();
    for text in args
        .all("can")
        .chain(all.into_iter().flat_map(|a| a.split(',')))
    {
        let pair = text.split_once('=');
        let pair = pair.filter(|(n, i)| !n.is_empty() && !i.is_empty());
        let (network, interface) =
            pair.ok_or_else(|| wrong(name, text, "NETWORK=INTERFACE, such as CAN=vcan0"))?;
        if !known.contains(&network) {
            let known = match known.is_empty() {
                true => "there is none, see --transceiver".to_owned(),
                false => format!("known: {}", known.join(", ")),
            };
            return Err(usage(format!(
                "--{name} {text}: no CAN network `{network}`; {known}"
            )));
        }
        if out
            .insert(network.to_owned(), interface.to_owned())
            .is_some()
        {
            return Err(usage(format!(
                "--{name}: network `{network}` is given twice"
            )));
        }
    }
    let missing = known.iter().find(|n| !out.contains_key(**n));
    if let (Some(missing), Some(_)) = (missing, all) {
        return Err(usage(format!(
            "--can-host leaves out the network `{missing}`"
        )));
    }
    Ok(out)
}

/// Adds what the user can do about the error.
fn explain(interface: &str, e: &io::Error) -> String {
    if e.kind() == ErrorKind::PermissionDenied && e.raw_os_error().is_none() {
        return format!("{e}: --allow-physical-can");
    }
    // The text is meant to be pasted into a shell.
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    if !interface.chars().all(plain) || interface.starts_with('-') {
        return e.to_string();
    }
    let number = interface.strip_prefix("vcan").unwrap_or_default();
    let is_virtual = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit());
    let command = match e.kind() {
        ErrorKind::NotFound if is_virtual => {
            format!("sudo ip link add dev {interface} type vcan && sudo ip link set {interface} up")
        }
        ErrorKind::NetworkDown if is_virtual => format!("sudo ip link set {interface} up"),
        ErrorKind::NetworkDown => {
            format!("sudo ip link set {interface} up type can bitrate BITRATE")
        }
        _ => return e.to_string(),
    };
    format!("{e}. Try: {command}")
}

fn problems(stats: &CanStats) -> String {
    let mut out = String::new();
    for (count, what) in [
        (stats.dropped_in, "host frames dropped"),
        (stats.dropped_out, "firmware frames dropped"),
        (stats.bus_errors, "errors on the simulated bus"),
        (stats.bus_off, "times bus-off"),
        (stats.errors, "problems of the interface"),
    ] {
        if count > 0 {
            let _ = write!(out, "{count} {what}, ");
        }
    }
    let last = stats.last_problem.as_deref().unwrap_or("unknown");
    format!("{out}last: {last}")
}

impl Live {
    /// Joins the outside nodes: links, the recording to replay and those of --can-rate.
    pub fn open(args: &Args, board: &mut Board) -> Result<Self> {
        let wanted = wanted(args, board)?;
        let live = !wanted.is_empty();
        for name in ["can-record", "allow-physical-can"] {
            if args.flag(name) && !live {
                return Err(usage(format!("--{name} needs --can or --can-host")));
            }
        }
        let recording = args.get("can-replay");
        if recording.is_some() && live {
            return Err(usage("--can-replay does not go with a live interface"));
        }
        for text in args.all("can-send") {
            let network = network(text).0.or(board.default_network());
            if let Some(name) = network.filter(|n| wanted.contains_key(*n)) {
                return Err(usage(format!(
                    "--can-send {text}: network {name} is linked to the host, which would not see \
                     the frame. Send it there, for example with cansend"
                )));
            }
        }
        let mut rates = BTreeMap::new();
        for text in args.all("can-rate") {
            let (name, rate) = network(text);
            let node = can_node(rate);
            let node = node.ok_or_else(|| wrong("can-rate", text, "a bit rate such as 500k"))?;
            let linked = match name {
                Some(name) => wanted.contains_key(name),
                None => live,
            };
            if linked {
                if rates.insert(name, node).is_some() {
                    return Err(usage("--can-rate is given twice for one network"));
                }
                continue;
            }
            let joined = board.join_can(name, node);
            joined.map_err(|e| usage(format!("--can-rate {text}: {e}")))?;
        }
        if let Some(file) = recording {
            let text = File::open(file).map_err(|e| load(format!("{file}: {e}")))?;
            let read = replay(board, BufReader::new(text));
            read.map_err(|e| load(format!("{file}: {e}")))?;
        }
        let clock = match args.get("pace") {
            None => live,
            Some("wall") => true,
            Some("fast") => false,
            Some(other) => return Err(wrong("pace", other, "wall or fast")),
        };
        let allow = match args.flag("allow-physical-can") {
            true => HostCan::PhysicalAllowed,
            false => HostCan::VirtualOnly,
        };
        let mut ports = Vec::new();
        for (network, interface) in wanted {
            let port = SocketCan::open(&interface, allow);
            let port = port.map_err(|e| usage(explain(&interface, &e)))?;
            ports.push((network, interface, port));
        }
        // After all checks, so that a wrong command line leaves no file.
        let record = args.get("can-record").map(|file| {
            let created = File::create_new(file);
            created.map_err(|e| usage(format!("--can-record {file}: {e}")))
        });
        let record = record.transpose()?.map(Arc::new);
        let mut links = Vec::new();
        for (network, interface, port) in ports {
            let named = rates.get(&Some(network.as_str()));
            let node = *named.or(rates.get(&None)).unwrap_or(&USUAL);
            let node = CanNode {
                crowd: true,
                ..node
            };
            let record = record.clone().map(|file| Box::new(file) as Box<dyn Write>);
            let bridge = CanBridge::new(board, &network, node, port, record);
            let bridge = bridge.map_err(|e| usage(format!("--can {network}={interface}: {e}")))?;
            links.push(Link {
                network,
                interface,
                bridge,
                threshold: 1,
                shown: 0,
            });
        }
        Ok(Live {
            links,
            clock: clock.then(WallClock::default),
            late: 1,
        })
    }

    /// Longest stretch of a run without a call of [`Live::step`].
    pub fn slice(&self) -> Option<u64> {
        (self.is_live() || self.clock.is_some()).then_some(SLICE)
    }
    pub fn is_live(&self) -> bool {
        !self.links.is_empty()
    }

    /// Starts to keep time, also after a stop.
    pub fn resume(&mut self, board: &Board) {
        if let Some(clock) = &mut self.clock {
            clock.keep(board.now());
        }
    }

    /// Exchanges frames with the host and waits for real time.
    pub fn step(&mut self, board: &mut Board) {
        self.exchange(board);
        if let Some(clock) = &mut self.clock {
            clock.keep(board.now());
            let lost = u64::try_from(clock.lost().as_millis()).unwrap_or(u64::MAX);
            if lost >= self.late {
                self.late = lost.saturating_mul(2);
                say!("pace: too slow for real time, {lost} ms lost so far");
            }
        }
    }

    pub fn exchange(&mut self, board: &mut Board) {
        for link in &mut self.links {
            link.bridge.pump(board);
            let count = link.bridge.stats().problems();
            // A lasting problem would fill the screen.
            if count >= link.threshold {
                link.threshold = count.saturating_mul(2);
                link.report();
            }
        }
    }

    /// Hands over the last frames and reports what was not delivered.
    pub fn finish(&mut self, board: &Board) {
        for link in &mut self.links {
            for n in 1..=LAST_TRIES {
                if !link.bridge.finish(board, n == LAST_TRIES) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            if link.bridge.stats().problems() > link.shown {
                link.report();
            }
            let waiting = link.waiting();
            if waiting > 0 {
                say!(
                    "can {} ({}): {waiting} host frames were not on the simulated bus yet",
                    link.network,
                    link.interface
                );
            }
        }
    }

    /// One line for each link.
    pub fn summary(&self) -> String {
        let mut out = String::new();
        for link in &self.links {
            let stats = link.bridge.stats();
            let _ = writeln!(
                out,
                "{:<7} {}, {} frames from the host, {} frames to the host",
                link.network, link.interface, stats.delivered, stats.sent
            );
            if stats.problems() > 0 {
                let _ = writeln!(out, "{:<7} {}", link.network, problems(stats));
            }
        }
        out
    }

    pub fn json(&self) -> Value {
        let link = |link: &Link| {
            let stats = link.bridge.stats();
            json!({
                "network": link.network,
                "interface": link.interface,
                "from_host": stats.delivered,
                "waiting": link.waiting(),
                "to_host": stats.sent,
                "dropped_from_host": stats.dropped_in,
                "dropped_to_host": stats.dropped_out,
                "bus_errors": stats.bus_errors,
                "bus_off": stats.bus_off,
                "interface_problems": stats.errors,
                "last_problem": stats.last_problem,
            })
        };
        self.links.iter().map(link).collect()
    }
}

impl Link {
    fn report(&mut self) {
        let stats = self.bridge.stats();
        self.shown = stats.problems();
        say!(
            "can {} ({}): {}",
            self.network,
            self.interface,
            problems(stats)
        );
    }
    /// Frames that were taken over and have not passed the simulated bus.
    fn waiting(&self) -> u64 {
        let stats = self.bridge.stats();
        stats.admitted.saturating_sub(stats.delivered)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_say_what_to_do() {
        let text = |name: &str, kind| explain(name, &io::Error::new(kind, "x"));
        assert_eq!(
            text("vcan7", ErrorKind::NotFound),
            "x. Try: sudo ip link add dev vcan7 type vcan && sudo ip link set vcan7 up"
        );
        assert_eq!(
            text("vcan7", ErrorKind::NetworkDown),
            "x. Try: sudo ip link set vcan7 up"
        );
        assert_eq!(
            text("can0", ErrorKind::NetworkDown),
            "x. Try: sudo ip link set can0 up type can bitrate BITRATE"
        );
        assert_eq!(
            text("can0", ErrorKind::PermissionDenied),
            "x: --allow-physical-can"
        );
        for name in ["can0", "vcan", "vcan0;reboot", "-h"] {
            assert_eq!(text(name, ErrorKind::NotFound), "x");
        }
    }
}
