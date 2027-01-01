//! From the options of a command to a board with firmware, and the run that reports events.

use crate::args::{Args, Opt, many, opt, wrong};
use crate::exit::{Exit, Failure, Result, load, simulation, usage};
use crate::firmware;
use crate::live::Live;
use crate::report::{Recorder, Sink};
use sim_board::quantity::{parse_hertz, parse_time, parse_volts};
use sim_board::{Action, Board, BoardOptions, CAN_NETWORK, CanNode, CanPads, parse_frame};
use sim_kernel::SimTime;
use sim_mcu::{Boot, Stop};
use std::path::Path;
use tricore_debug::Firmware;

pub const DEFAULT_BOARD: &str = "KIT_A2G_TC375_LITE";
/// Text before this moment would reach a UART that is not set up yet.
const UART_TIME: &str = "10ms";
/// Events are printed in order of time after each stretch of this length.
const SLICE: u64 = 10_000_000_000;

/// What to simulate.
pub const TARGET: &[Opt] = &[
    opt("board", "B", "Board. Default: KIT_A2G_TC375_LITE."),
    opt(
        "device",
        "D",
        "Bare device instead of a board, such as TC37x.",
    ),
    opt("package", "P", "Package of a bare device, such as LQFP176."),
    opt(
        "boot",
        "entry|header",
        "Start at the entry of the file, or as the boot mode header says.",
    ),
    opt(
        "allow-unsupported",
        "",
        "Go on at registers without a model: they read 0.",
    ),
    opt(
        "pad-delays",
        "",
        "Apply the propagation delays of the pads.",
    ),
    opt("vext", "VOLTS", "Supply of the pads."),
];

/// What is connected to it.
pub const OUTSIDE: &[Opt] = &[
    opt(
        "baud",
        "RATE",
        "Bit rate of the terminals. Default: 115200.",
    ),
    many(
        "uart",
        "TX,RX",
        "Connect a terminal to these pads of the chip.",
    ),
    many(
        "transceiver",
        "[NET=]TXD,RXD",
        "Connect these pads to a CAN network. Default: CAN, that of the board.",
    ),
    many(
        "can-rate",
        "[NET=]RATE[/FDRATE][,silent]",
        "Join a CAN network as a node, which acknowledges frames unless it is silent.",
    ),
    many(
        "unplug",
        "PART",
        "Leave out a part of the board, such as USB_UART.",
    ),
    many("wire", "PAD,PAD", "Join two pads."),
];

/// What happens to it.
pub const STIMULI: &[Opt] = &[
    opt("time", "T", "Simulated time. Default: 1s."),
    many(
        "press",
        "BUTTON@T[..T]",
        "Press a button, and release it at the second time.",
    ),
    many(
        "set",
        "PAD=V@T",
        "Drive a pad: 0, 1, z (open), up, down (resistor) or a voltage.",
    ),
    many(
        "fault",
        "PAD=F@T",
        "Break a pad: stuck0, stuck1, open, weak, short:GND|VDD|PAD.",
    ),
    many(
        "uart-in",
        "TEXT[@T]",
        "Send text to the last terminal. \\r \\n \\xNN. Default time: 10ms.",
    ),
    many(
        "can-send",
        "[NET=]ID#DATA@T",
        "Send a CAN frame, in the notation of cansend. Needs --can-rate.",
    ),
];

pub const SYNTAX: &str = "\
PAD is a pad (P00.5, AN0) or a name on the board (LED1, POT, X1.3, USB_UART.TX).
T is a time such as 250ms, 10us or 1.5s. Without @T it is 0s.

A network that --can links has 500 kbit/s, and 2 Mbit/s for CAN FD data, or what --can-rate says.
The link is a node on the simulated bus. It acknowledges frames even if nobody listens on the host.
Recorded host frames (--can-record) repeat the same run with --can-replay.";

pub struct Session {
    pub board: Board,
    pub firmware: Firmware,
    pub live: Live,
}

fn pair(name: &str, text: &str) -> Result<(String, String)> {
    let parts = text.split_once(',');
    let parts = parts.filter(|(a, b)| !a.is_empty() && !b.is_empty());
    let (a, b) = parts.ok_or_else(|| wrong(name, text, "two pads, such as P14.0,P14.1"))?;
    Ok((a.to_owned(), b.to_owned()))
}

/// Splits `WHAT@T`. Without a time it is `default`.
fn timed<'a>(name: &str, text: &'a str, default: SimTime) -> Result<(&'a str, SimTime)> {
    match text.rsplit_once('@') {
        None => Ok((text, default)),
        Some((what, at)) => {
            let at = parse_time(at);
            let at = at.ok_or_else(|| wrong(name, text, "a time such as 250ms after @"))?;
            Ok((what, at))
        }
    }
}

/// Splits `NETWORK=WHAT`.
pub fn network(text: &str) -> (Option<&str>, &str) {
    match text.split_once('=') {
        Some((network, what)) => (Some(network), what),
        None => (None, text),
    }
}

/// Purpose: Turn the stimulus options into timed actions.
fn actions(args: &Args) -> Result<Vec<(SimTime, Action)>> {
    let mut out = Vec::new();
    for text in args.all("press") {
        let (button, times) = text.split_once('@').unwrap_or((text, "0s"));
        let (from, to) = match times.split_once("..") {
            Some((from, to)) => (from, Some(to)),
            None => (times, None),
        };
        let time = |t| parse_time(t).ok_or_else(|| wrong("press", text, "BUTTON@T or BUTTON@T..T"));
        let from = time(from)?;
        out.push((from, Action::Press(button.to_owned())));
        if let Some(to) = to {
            let to = time(to)?;
            if to <= from {
                return Err(wrong("press", text, "a release after the press"));
            }
            out.push((to, Action::Release(button.to_owned())));
        }
    }
    let assignment = |name, text| {
        let (what, at) = timed(name, text, SimTime::ZERO)?;
        let (pad, value) = what
            .split_once('=')
            .ok_or_else(|| wrong(name, text, "PAD=VALUE@T"))?;
        Ok((pad.to_owned(), value, at))
    };
    for text in args.all("set") {
        let (pad, value, at) = assignment("set", text)?;
        let value = value
            .parse()
            .map_err(|e| usage(format!("--set {text}: {e}")))?;
        out.push((at, Action::Set(pad, value)));
    }
    for text in args.all("fault") {
        let (pad, value, at) = assignment("fault", text)?;
        let value = value
            .parse()
            .map_err(|e| usage(format!("--fault {text}: {e}")))?;
        out.push((at, Action::Fault(pad, value)));
    }
    for text in args.all("uart-in") {
        // The text itself may have an @.
        let split = text.rsplit_once('@');
        let split = split.and_then(|(what, at)| Some((what, parse_time(at)?)));
        let (what, at) = split.unwrap_or((text, parse_time(UART_TIME).unwrap_or_default()));
        let bytes = unescape(what);
        let bytes = bytes.ok_or_else(|| wrong("uart-in", text, "\\r, \\n, \\t, \\\\ or \\xNN"))?;
        out.push((at, Action::Uart(bytes)));
    }
    for text in args.all("can-send") {
        let (what, at) = timed("can-send", text, SimTime::ZERO)?;
        let (network, frame) = network(what);
        let frame = parse_frame(frame).map_err(|e| usage(format!("--can-send {e}")))?;
        out.push((at, Action::Can(network.map(str::to_owned), frame)));
    }
    if args.flag("can-send") && !args.flag("can-rate") && !args.flag("can-replay") {
        return Err(usage("--can-send needs --can-rate with the bit rate"));
    }
    Ok(out)
}

/// Text with the escapes of C for control characters.
pub fn unescape(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        if c != '\\' {
            out.extend(c.encode_utf8(&mut [0; 4]).bytes());
            continue;
        }
        out.push(match rest.next()? {
            'r' => b'\r',
            'n' => b'\n',
            't' => b'\t',
            '0' => 0,
            '\\' => b'\\',
            'x' => {
                let (high, low) = (rest.next()?.to_digit(16)?, rest.next()?.to_digit(16)?);
                (high << 4 | low) as u8
            }
            _ => return None,
        });
    }
    Some(out)
}

/// A node from `500k`, `500k/2M` or `500k,silent`.
pub fn can_node(text: &str) -> Option<CanNode> {
    let (rates, silent) = match text.strip_suffix(",silent") {
        Some(rates) => (rates, true),
        None => (text, false),
    };
    let hertz = |t: &str| u32::try_from(parse_hertz(t)?).ok();
    let (bit_rate, data_rate) = match rates.split_once('/') {
        Some((rate, data)) => (hertz(rate)?, Some(hertz(data)?)),
        None => (hertz(rates)?, None),
    };
    Some(CanNode {
        bit_rate,
        data_rate,
        silent,
        crowd: false,
    })
}

impl Session {
    /// Purpose: Build the board of a command line, load the firmware and plan the stimuli.
    /// Requirements: None
    /// Plans: 85@plans/20270101_013114_tricore-emulator-parallel-build.md
    pub fn new(args: &Args, path: &Path) -> Result<Self> {
        let pairs = |name| {
            let pairs = args.all(name).map(|t| pair(name, t));
            pairs.collect::<Result<Vec<_>>>()
        };
        let transceivers = args.all("transceiver").map(|text| {
            let (network, pads) = network(text);
            let (txd, rxd) = pair("transceiver", pads)?;
            Ok(CanPads {
                network: network.unwrap_or(CAN_NETWORK).to_owned(),
                txd,
                rxd,
            })
        });
        let options = BoardOptions {
            allow_unsupported: args.flag("allow-unsupported"),
            pad_delays: args.flag("pad-delays"),
            package: args.get("package").map(str::to_owned),
            vext: args.read("vext", "a voltage such as 5V", parse_volts)?,
            baud: args
                .read("baud", "a bit rate", parse_hertz)?
                .unwrap_or(BoardOptions::default().baud),
            terminals: pairs("uart")?,
            transceivers: transceivers.collect::<Result<_>>()?,
            unplugged: args.all("unplug").map(str::to_owned).collect(),
            ..BoardOptions::default()
        };
        let header = match args.get("boot") {
            None | Some("entry") => false,
            Some("header") => true,
            Some(other) => return Err(wrong("boot", other, "entry or header")),
        };
        let mut session =
            Self::build(args.get("board"), args.get("device"), options, header, path)?;
        session.live = Live::open(args, &mut session.board)?;
        for text in args.all("wire") {
            let (a, b) = pair("wire", text)?;
            let wired = session.board.apply(&Action::Wire(a, b, true));
            wired.map_err(|e| usage(format!("--wire {text}: {e}")))?;
        }
        for (at, action) in actions(args)? {
            session.board.schedule(at, action).map_err(usage)?;
        }
        Ok(session)
    }

    /// A board or device with firmware, after its reset.
    pub fn build(
        board: Option<&str>,
        device: Option<&str>,
        mut options: BoardOptions,
        header: bool,
        path: &Path,
    ) -> Result<Self> {
        let firmware = firmware::read(path)?;
        options.boot = match firmware.image.entry {
            Some(entry) if !header => Boot::Entry(entry),
            _ => Boot::Header,
        };
        let board = match (board, device) {
            (Some(_), Some(_)) => return Err(usage("give a board or a device, not both")),
            (None, Some(device)) => Board::bare(device, options),
            (Some(_), _) | (None, None) if options.package.is_some() => {
                return Err(usage("a board has its own package"));
            }
            (board, None) => Board::new(board.unwrap_or(DEFAULT_BOARD), options),
        };
        let mut board = board.map_err(usage)?;
        for block in firmware.image.blocks() {
            let loaded = board.mcu_mut().load(block.address, &block.data);
            loaded.map_err(|e| load(format!("{}: {e}", path.display())))?;
        }
        board
            .reset()
            .map_err(|e| load(format!("{}: {e}", path.display())))?;
        Ok(Session {
            board,
            firmware,
            live: Live::default(),
        })
    }

    pub fn time(args: &Args) -> Result<SimTime> {
        let time = args.read("time", "a time such as 2s", parse_time)?;
        Ok(time.unwrap_or(SimTime(1_000_000_000_000)))
    }

    /// Runs up to a time and passes the events to `sink` in the order of time.
    pub fn run(
        &mut self,
        until: SimTime,
        recorder: &mut Recorder,
        sink: &mut dyn Sink,
    ) -> Result<Stop> {
        let slice = self.live.slice().unwrap_or(SLICE);
        self.live.resume(&self.board);
        loop {
            let next = SimTime(self.board.now().0.saturating_add(slice)).min(until);
            let stop = self.board.run_until(next, recorder).map_err(simulation)?;
            self.live.step(&mut self.board);
            recorder.deliver(self, sink);
            // An idle chip may be woken by a stimulus in the next stretch.
            let goes_on = matches!(stop, Stop::Limit | Stop::Idle) && self.board.now() < until;
            if !goes_on || recorder.closed() {
                return Ok(stop);
            }
        }
    }

    /// Why the run ended, in words.
    pub fn reason(&self, stop: &Stop) -> String {
        let at = |core: usize, pc: u32| format!("CPU{core} at {}", self.place(core, pc));
        match stop {
            Stop::Limit => "time limit".to_owned(),
            Stop::Requested => "on request".to_owned(),
            Stop::Breakpoint { core, pc } => format!("breakpoint, {}", at(*core, *pc)),
            Stop::Watchpoint {
                core, pc, address, ..
            } => format!("watchpoint at 0x{address:08X}, {}", at(*core, *pc)),
            Stop::Debug { core, pc } => format!("DEBUG instruction, {}", at(*core, *pc)),
            Stop::Stepped => "step done".to_owned(),
            Stop::Idle => "nothing can happen any more".to_owned(),
            Stop::Unsupported { core, pc, what } => match core {
                Some(core) => format!("not modeled: {what}, {}", at(*core, *pc)),
                None => format!("not modeled: {what}"),
            },
        }
    }

    pub fn place(&self, core: usize, pc: u32) -> String {
        let canonical = self.board.mcu().canonical(core, pc);
        match firmware::describe(&self.firmware, pc) {
            None => firmware::place(&self.firmware, canonical),
            Some(_) => firmware::place(&self.firmware, pc),
        }
    }

    /// An early end is a failure of its own kind.
    pub fn check(&self, stop: &Stop) -> Option<Failure> {
        let exit = match stop {
            Stop::Unsupported { .. } => Exit::Unsupported,
            _ => return None,
        };
        let mut message = self.reason(stop);
        if exit == Exit::Unsupported {
            message += "\n--allow-unsupported goes on at registers without a model";
        }
        Some(Failure { exit, message })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::Command;
    use sim_board::Stimulus;

    const TEST: Command = Command {
        name: "x",
        operands: ("", 0, 0),
        about: "",
        notes: "",
        options: &[OUTSIDE, STIMULI],
    };

    fn read(words: &[&str]) -> std::result::Result<Vec<(u64, Action)>, String> {
        let args = TEST.parse(words.iter().map(|w| w.to_string()));
        let all = args.and_then(|a| actions(&a)).map_err(|e| e.message)?;
        Ok(all
            .into_iter()
            .map(|(t, a)| (t.0 / 1_000_000_000, a))
            .collect())
    }

    #[test]
    fn stimuli_have_a_time() {
        let b = || "BUTTON1".to_owned();
        assert_eq!(
            read(&["--press", "BUTTON1@5ms..7ms"]),
            Ok(vec![(5, Action::Press(b())), (7, Action::Release(b()))])
        );
        assert_eq!(
            read(&[
                "--set",
                "P00.7=1.5V@2ms",
                "--uart-in",
                "a@b\\n",
                "--uart-in",
                "c@3ms"
            ]),
            Ok(vec![
                (2, Action::Set("P00.7".into(), Stimulus::Volts(1_500_000))),
                (10, Action::Uart(b"a@b\n".to_vec())),
                (3, Action::Uart(b"c".to_vec())),
            ])
        );
        for wrong in [
            ["--press", "BUTTON1@7ms..5ms"],
            ["--press", "BUTTON1@x"],
            ["--set", "P00.7@5ms"],
            ["--set", "P00.7=2"],
            ["--fault", "P00.7=gone"],
            ["--can-send", "123#00@1ms"],
            ["--uart-in", "\\q"],
        ] {
            assert!(read(&wrong).is_err(), "{wrong:?}");
        }
    }

    #[test]
    fn can_rates_have_a_notation() {
        let node = |data_rate, silent| CanNode {
            bit_rate: 500_000,
            data_rate,
            silent,
            crowd: false,
        };
        assert_eq!(can_node("500k"), Some(node(None, false)));
        assert_eq!(
            can_node("500k/2M,silent"),
            Some(node(Some(2_000_000), true))
        );
        assert_eq!(can_node("fast"), None);
    }
}
