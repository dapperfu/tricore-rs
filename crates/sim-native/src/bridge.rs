//! A bridge between a CAN network of a board and a CAN interface of the host.

use crate::record::{Frame, Recorded};
use sim_board::{Action, Board, CanEntry, CanFrame, CanNode};
use sim_kernel::SimTime;
use std::collections::VecDeque;
use std::io::{self, ErrorKind, Write};

/// What comes from the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    Frame(CanFrame),
    /// The host dropped this many frames because they were not read in time.
    Lost(u64),
    /// A problem that the interface reports, such as bus-off.
    Problem(String),
}

/// The host side of a bridge. No call waits.
pub trait CanPort {
    fn receive(&mut self) -> io::Result<Option<HostEvent>>;
    /// The error `WouldBlock` means that the interface takes the frame later.
    fn send(&mut self, frame: &CanFrame) -> io::Result<()>;
}

impl<P: CanPort + ?Sized> CanPort for Box<P> {
    fn receive(&mut self) -> io::Result<Option<HostEvent>> {
        (**self).receive()
    }
    fn send(&mut self, frame: &CanFrame) -> io::Result<()> {
        (**self).send(frame)
    }
}

/// Counts of a bridge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CanStats {
    /// Frames of the host that the bridge took over. They are in the recording.
    pub admitted: u64,
    /// Those of them that were on the simulated bus without an error.
    pub delivered: u64,
    /// Frames of the firmware that the host took.
    pub sent: u64,
    /// Frames of the host that the firmware could not see. They are not in the recording.
    pub dropped_in: u64,
    /// Frames of the firmware that did not reach the host.
    pub dropped_out: u64,
    /// Error frames on the simulated bus. Its nodes repeat the frame.
    pub bus_errors: u64,
    /// How often the outside node went bus-off.
    pub bus_off: u64,
    /// Failures of the interface or of the recording.
    pub errors: u64,
    pub last_problem: Option<String>,
}

impl CanStats {
    /// Grows with everything that the user should know.
    pub fn problems(&self) -> u64 {
        self.dropped_in + self.dropped_out + self.bus_errors + self.bus_off + self.errors
    }
}

/// Host frames taken in one pump. The rest waits in the kernel.
const PER_PUMP: usize = 256;
/// Frames that may wait for the simulated bus or for the host.
const MAX_WAITING: usize = 1000;
/// Picoseconds from the present to the admission of a frame.
const DELAY: u64 = 1000;

/// Purpose: Make a CAN interface of the host the outside of a simulated CAN bus.
/// Rationale: The bridge is a node on the bus with real bits. Frames of the firmware reach it only
/// through the port configuration, the pads and a transceiver, and frames of the host arrive as
/// levels on the receive pad. It acknowledges as the nodes of the host bus would do, because the
/// host interface gives no acknowledgement back. So firmware cannot tell that nobody else is on
/// the host bus. A frame gets the virtual time of its admission, which depends on the host.
/// Therefore it can be recorded, and a recording gives the same run.
/// Constraints: A frame is complete on one bus before it starts on the other one.
/// Requirements: None
/// Plans: 35@plans/20270101_023010_examples-gcc-socketcan-dbc.md
pub struct CanBridge<P> {
    port: P,
    network: String,
    record: Option<Box<dyn Write>>,
    /// Next log entry of the bus.
    cursor: u64,
    /// Frames of the firmware that the host has not taken yet.
    waiting: VecDeque<CanFrame>,
    stats: CanStats,
}

impl<P: CanPort> CanBridge<P> {
    /// Joins a network of the board. Every admitted frame goes to `record`.
    pub fn new(
        board: &mut Board,
        network: &str,
        node: CanNode,
        port: P,
        record: Option<Box<dyn Write>>,
    ) -> Result<Self, String> {
        board.join_can(Some(network), node)?;
        let mut bridge = CanBridge {
            port,
            network: network.to_owned(),
            record,
            cursor: 0,
            waiting: VecDeque::new(),
            stats: CanStats::default(),
        };
        let network = network.to_owned();
        bridge.write(&Recorded::Joined { network, node });
        match bridge.stats.last_problem.take() {
            Some(e) => Err(e),
            None => Ok(bridge),
        }
    }
    pub fn stats(&self) -> &CanStats {
        &self.stats
    }

    /// Exchanges the frames that wait on both sides. Call it between short stretches of a run.
    pub fn pump(&mut self, board: &mut Board) {
        self.send_out(board);
        self.take_in(board);
    }

    /// Hands over what the firmware sent last. Frames that the host still refuses are dropped.
    /// Returns true when the host may take more a moment later.
    pub fn finish(&mut self, board: &Board, last: bool) -> bool {
        self.send_out(board);
        if last && !self.waiting.is_empty() {
            self.stats.dropped_out += self.waiting.len() as u64;
            self.waiting.clear();
            self.problem("the host interface takes no more frames");
        }
        !self.waiting.is_empty()
    }

    fn problem(&mut self, text: impl ToString) {
        self.stats.last_problem = Some(text.to_string());
    }

    fn send_out(&mut self, board: &Board) {
        let Some(bus) = board.can_network(&self.network) else {
            return;
        };
        let (entries, lost, next) = bus.since(self.cursor);
        self.cursor = next;
        if lost > 0 {
            self.stats.dropped_out += lost;
            self.problem("the log of the bus was read too late");
        }
        for (_, entry) in entries {
            match entry {
                CanEntry::Received(f) if self.waiting.len() < MAX_WAITING => {
                    self.waiting.push_back(*f);
                }
                CanEntry::Received(_) => {
                    self.stats.dropped_out += 1;
                    self.problem("the host interface does not take the frames fast enough");
                }
                CanEntry::Sent(_) => self.stats.delivered += 1,
                CanEntry::Error(e) => {
                    self.stats.bus_errors += 1;
                    self.problem(format!("{e:?} error on the simulated bus"));
                }
                CanEntry::BusOff => {
                    self.stats.bus_off += 1;
                    self.problem("the outside node is bus-off");
                }
            }
        }
        while let Some(f) = self.waiting.front() {
            match self.port.send(f) {
                Ok(()) => self.stats.sent += 1,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return,
                Err(e) => {
                    self.stats.dropped_out += 1;
                    self.problem(e);
                }
            }
            self.waiting.pop_front();
        }
    }

    fn take_in(&mut self, board: &mut Board) {
        for _ in 0..PER_PUMP {
            let frame = match self.port.receive() {
                Ok(None) => return,
                Ok(Some(HostEvent::Frame(f))) => f,
                Ok(Some(HostEvent::Lost(n))) => {
                    self.stats.dropped_in += n;
                    self.problem("the host dropped frames that were not read in time");
                    continue;
                }
                Ok(Some(HostEvent::Problem(text))) => {
                    self.stats.errors += 1;
                    self.problem(text);
                    continue;
                }
                Err(e) => {
                    self.stats.errors += 1;
                    self.problem(e);
                    return;
                }
            };
            if let Err(e) = self.admit(board, frame) {
                self.stats.dropped_in += 1;
                self.problem(e);
            }
        }
    }

    fn admit(&mut self, board: &mut Board, frame: CanFrame) -> Result<(), String> {
        let waiting = self.stats.admitted.saturating_sub(self.stats.delivered);
        if waiting >= MAX_WAITING as u64 {
            return Err("the simulated bus does not take the frames fast enough".to_owned());
        }
        let time = SimTime(board.now().0.saturating_add(DELAY));
        let action = Action::Can(Some(self.network.clone()), frame);
        board.schedule(time, action)?;
        self.stats.admitted += 1;
        self.write(&Recorded::Frame {
            network: self.network.clone(),
            frame: Frame::new(time, &frame),
        });
        Ok(())
    }

    /// Writes at once, so that an interrupted run keeps its recording.
    fn write(&mut self, line: &Recorded) {
        let Some(record) = &mut self.record else {
            return;
        };
        let text = serde_json::to_string(line).map_err(io::Error::other);
        let written = text.and_then(|l| record.write_all(format!("{l}\n").as_bytes()));
        if let Err(e) = written {
            self.stats.errors += 1;
            self.problem(format!("recording: {e}"));
        }
    }
}
