//! Events of a run as lines of text.

use crate::firmware;
use crate::session::Session;
use sim_board::{Board, CanEntry, LedState, Level, frame_text};
use sim_kernel::SimTime;
use sim_mcu::Observer;
use sim_nets::NetState;
use std::collections::BTreeMap;
use std::io::{BufWriter, Write};

/// Takes finished lines.
pub trait Sink {
    /// Returns false when nobody reads any more.
    fn line(&mut self, text: &str) -> bool;
}

/// Drops all events.
pub struct Quiet;
impl Sink for Quiet {
    fn line(&mut self, _text: &str) -> bool {
        true
    }
}

/// Lines on standard output while the simulation runs.
pub struct Printer(BufWriter<std::io::Stdout>);

impl Printer {
    pub fn new() -> Self {
        Printer(BufWriter::new(std::io::stdout()))
    }
}
impl Sink for Printer {
    fn line(&mut self, text: &str) -> bool {
        writeln!(self.0, "{text}").is_ok()
    }
}

#[derive(Clone, Debug)]
enum Event {
    Level {
        watch: usize,
        state: NetState,
    },
    Trap {
        core: usize,
        pc: u32,
        class: u8,
        tin: u8,
    },
    Reset(String),
    Instruction {
        core: usize,
        pc: u32,
    },
    Uart(Vec<u8>),
    /// With the name of the network if there are several.
    Can(Option<String>, CanEntry),
}

struct Watch {
    pad: String,
    /// LED name and the level that lights it.
    led: Option<(String, Option<bool>)>,
    last: Level,
    printed: usize,
}

/// A trap that happened.
#[derive(Clone, Debug)]
pub struct Trap {
    pub time: SimTime,
    pub core: usize,
    pub pc: u32,
    pub class: u8,
    pub tin: u8,
}

/// Traps kept for the report. A firmware that traps in a loop makes millions.
const MAX_TRAPS: usize = 1000;
/// Text that waited this long for the end of its line is printed.
const LINE_GAP: u64 = 5_000_000_000;

/// Collects what the observer of a run sees.
///
/// Purpose: Show levels, text, frames and traps in the order of time.
/// Rationale: The terminal and the CAN node are read after each stretch of the run, so events are
/// sorted before they are printed.
/// Requirements: None
/// Plans: 85@plans/20270101_013114_tricore-emulator-parallel-build.md
pub struct Recorder {
    watches: Vec<Watch>,
    /// By the name of the net.
    nets: BTreeMap<String, usize>,
    events: Vec<(SimTime, Event)>,
    trace: bool,
    /// Lines per pad, and for all traps.
    limit: usize,
    pub traps: Vec<Trap>,
    pub trap_count: u64,
    pub resets: Vec<(SimTime, String)>,
    text: Option<(SimTime, Vec<u8>)>,
    characters: usize,
    /// Entries taken from the log of each CAN network.
    frames: BTreeMap<String, u64>,
    closed: bool,
}

impl Recorder {
    /// Watches the pads of `names`. They are also recorded by the board.
    pub fn new(
        board: &mut Board,
        names: &[String],
        limit: usize,
        trace: bool,
    ) -> Result<Self, String> {
        let mut recorder = Recorder {
            watches: Vec::new(),
            nets: BTreeMap::new(),
            events: Vec::new(),
            trace,
            limit,
            traps: Vec::new(),
            trap_count: 0,
            resets: Vec::new(),
            text: None,
            characters: 0,
            frames: BTreeMap::new(),
            closed: false,
        };
        let leds = board.leds();
        for name in names {
            let pad = board.watch(name)?;
            let Some(net) = board.net_name(&pad).map(str::to_owned) else {
                continue;
            };
            if recorder.nets.contains_key(&net) {
                continue;
            }
            let led = leds.iter().find(|l| l.net == pad);
            recorder.nets.insert(net, recorder.watches.len());
            recorder.watches.push(Watch {
                led: led.map(|l| (l.name.clone(), l.active_high)),
                last: board.net_state(&pad).unwrap_or(NetState::FLOATING).into(),
                printed: 0,
                pad,
            });
        }
        Ok(recorder)
    }

    /// Nobody reads the output any more.
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// Prints what happened since the last call.
    pub fn deliver(&mut self, session: &Session, sink: &mut dyn Sink) {
        self.collect(&session.board);
        let mut events = std::mem::take(&mut self.events);
        events.sort_by_key(|e| e.0);
        for (time, event) in &events {
            if let Some(text) = self.describe(session, event)
                && !self.closed
            {
                self.closed = !sink.line(&format!("{}  {text}", stamp(*time)));
            }
        }
    }

    /// Takes new characters and frames. A line of text is one event at the time of its first
    /// character.
    fn collect(&mut self, board: &Board) {
        if let Some(terminal) = board.terminal() {
            let new = terminal.received().iter().skip(self.characters);
            for c in new {
                let (_, text) = self.text.get_or_insert((c.time, Vec::new()));
                text.push(c.character.data as u8);
                self.characters += 1;
                if text.last() == Some(&b'\n') {
                    self.flush_text();
                }
            }
            let last = terminal.received().last().map_or(0, |c| c.time.0);
            if board.now().0.saturating_sub(last) > LINE_GAP {
                self.flush_text();
            }
        }
        let networks = board.can_networks();
        for &name in &networks {
            let Some(bus) = board.can_network(name) else {
                continue;
            };
            let taken = self.frames.entry(name.to_owned()).or_default();
            let (entries, _, next) = bus.since(*taken);
            *taken = next;
            for (time, entry) in entries {
                let label = (networks.len() > 1).then(|| name.to_owned());
                self.events.push((*time, Event::Can(label, entry.clone())));
            }
        }
    }

    fn flush_text(&mut self) {
        if let Some((time, text)) = self.text.take() {
            self.events.push((time, Event::Uart(text)));
        }
    }

    /// Prints the text that waits for the end of its line.
    pub fn finish(&mut self, session: &Session, sink: &mut dyn Sink) {
        self.flush_text();
        self.deliver(session, sink);
    }

    fn describe(&mut self, session: &Session, event: &Event) -> Option<String> {
        Some(match event {
            Event::Level { watch, state } => {
                let w = self.watches.get_mut(*watch)?;
                let level = Level::from(*state);
                if level == w.last {
                    return None;
                }
                w.last = level;
                w.printed += 1;
                if w.printed > self.limit {
                    let first = w.printed == self.limit + 1;
                    return first
                        .then(|| format!("{:<7} changes on, only counted from here", w.pad));
                }
                let led = w.led.as_ref().map(|(name, active)| {
                    let state = active.map_or(LedState::Unknown, |a| LedState::of(*state, a));
                    format!("  {name} {}", led_text(state))
                });
                format!("{:<7} {level}{}", w.pad, led.unwrap_or_default())
            }
            Event::Trap {
                core,
                pc,
                class,
                tin,
            } => format!(
                "CPU{core}    trap class {class} TIN {tin} ({}) at {}",
                trap_name(*class, *tin),
                session.place(*core, *pc)
            ),
            Event::Reset(reason) => format!("reset   {}", reason.trim_end_matches(" reset")),
            Event::Instruction { core, pc } => {
                let mut word = [0; 4];
                let mcu = session.board.mcu();
                // The last instruction of a memory has only two bytes.
                let _ = mcu.peek(*core, *pc, &mut word) || mcu.peek(*core, *pc, &mut word[..2]);
                let text = crate::code::text(u32::from_le_bytes(word), *pc);
                let symbol = firmware::describe(&session.firmware, *pc);
                let symbol = symbol.map_or_else(String::new, |s| format!("  <{s}>"));
                format!("CPU{core}    {pc:08X}  {text}{symbol}")
            }
            Event::Uart(text) => format!("uart    \"{}\"", text.escape_ascii()),
            Event::Can(None, entry) => format!("can     {}", can_text(entry)),
            Event::Can(Some(network), entry) => format!("can     {network} {}", can_text(entry)),
        })
    }
}

impl Observer for Recorder {
    fn net_change(&mut self, t: SimTime, net: &str, state: NetState) {
        if let Some(watch) = self.nets.get(net) {
            let watch = *watch;
            // A fast signal would fill the memory with events that are not printed.
            if self.watches[watch].printed <= self.limit {
                self.events.push((t, Event::Level { watch, state }));
            }
        }
    }
    fn trap(&mut self, t: SimTime, core: usize, pc: u32, class: u8, tin: u8) {
        self.trap_count += 1;
        if self.traps.len() < MAX_TRAPS {
            self.traps.push(Trap {
                time: t,
                core,
                pc,
                class,
                tin,
            });
        }
        if self.traps.len() <= self.limit {
            let trap = Event::Trap {
                core,
                pc,
                class,
                tin,
            };
            self.events.push((t, trap));
        }
    }
    fn instruction(&mut self, t: SimTime, core: usize, pc: u32) {
        self.events.push((t, Event::Instruction { core, pc }));
    }
    fn wants_instructions(&self) -> bool {
        self.trace
    }
    fn reset(&mut self, t: SimTime, reason: &str) {
        self.resets.push((t, reason.to_owned()));
        self.events.push((t, Event::Reset(reason.to_owned())));
    }
}

/// Seconds with nanoseconds, so that lines of one run align.
pub fn stamp(time: SimTime) -> String {
    let ns = time.0 / 1000;
    format!("{:>3}.{:09}", ns / 1_000_000_000, ns % 1_000_000_000)
}

pub fn led_text(state: LedState) -> &'static str {
    match state {
        LedState::On => "on",
        LedState::Off => "off",
        LedState::Unknown => "unknown",
    }
}

pub fn can_text(entry: &CanEntry) -> String {
    match entry {
        CanEntry::Received(f) => format!("received {}", frame_text(f)),
        CanEntry::Sent(f) => format!("sent {}", frame_text(f)),
        CanEntry::Error(e) => format!("error {e:?}"),
        CanEntry::BusOff => "bus-off".to_owned(),
    }
}

/// Reference: iLLD BaseSw/iLLD/TC3xx/Tricore/Cpu/Trap/IfxCpu_Trap.h, IfxCpu_Trap_Class and the
/// trap identifications below it
pub fn trap_name(class: u8, tin: u8) -> &'static str {
    match (class, tin) {
        (0, 0) => "virtual address fill",
        (0, 1) => "virtual address protection",
        (1, 1) => "privileged instruction",
        (1, 2) => "memory protection read",
        (1, 3) => "memory protection write",
        (1, 4) => "memory protection execute",
        (1, 5) => "peripheral access in user mode",
        (1, 6) => "null address",
        (1, 7) => "global register write",
        (2, 1) => "illegal opcode",
        (2, 2) => "unimplemented opcode",
        (2, 3) => "invalid operand",
        (2, 4) => "data address alignment",
        (2, 5) => "invalid memory address",
        (3, 1) => "free context list depletion",
        (3, 2) => "call depth overflow",
        (3, 3) => "call depth underflow",
        (3, 4) => "free context list underflow",
        (3, 5) => "call stack underflow",
        (3, 6) => "context type",
        (3, 7) => "nesting error",
        (4, 1) => "program fetch synchronous error",
        (4, 2) => "data access synchronous error",
        (4, 3) => "data access asynchronous error",
        (4, 4) => "coprocessor trap asynchronous error",
        (4, 5) => "program memory integrity error",
        (4, 6) => "data memory integrity error",
        (4, 7) => "temporal asynchronous error",
        (5, 1) => "overflow",
        (5, 2) => "sticky overflow",
        (6, _) => "system call",
        (7, 0) => "non-maskable interrupt",
        _ => "unknown",
    }
}
