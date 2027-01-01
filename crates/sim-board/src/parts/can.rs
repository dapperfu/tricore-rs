//! A CAN bus with the transceivers of the board and an optional node of the user.

use super::Part;
use periph_can::{
    CanError, CanFrame, CanWire, Participant, ParticipantConfig, ParticipantEvent, Transceiver,
};
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_nets::Drive;

/// Something that the node of the user saw on the bus.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CanEntry {
    /// From the chip.
    Received(CanFrame),
    /// A frame of the user that somebody acknowledged.
    Sent(CanFrame),
    Error(CanError),
    BusOff,
}

/// The node that stands for everything outside the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CanNode {
    pub bit_rate: u32,
    /// Data bit rate of CAN FD. `None` for a node that knows classic frames only.
    pub data_rate: Option<u32>,
    /// Listens and never acknowledges or sends.
    pub silent: bool,
    /// Whether there are more nodes behind it, which acknowledge its frames. A link to a live bus
    /// needs them: its frames have been acknowledged there before.
    pub crowd: bool,
}

impl CanNode {
    fn config(&self) -> ParticipantConfig {
        ParticipantConfig {
            clock_hz: CAN_CLOCK,
            bit_rate: self.bit_rate,
            data_rate: self.data_rate,
            sample_percent: 80,
            silent: self.silent,
        }
    }
}

/// Clock of the outside nodes. It has whole quanta for all usual bit rates up to 8 Mbit/s.
const CAN_CLOCK: u32 = 80_000_000;
/// Entries of the log before the oldest ones are dropped, for runs that last for hours.
const LOG_LIMIT: usize = 200_000;
/// Wire nodes that do not belong to the chip.
const OUTSIDE: usize = 2;

/// Transceivers on one bus. Each connects a transmit and a receive pad of the chip.
///
/// Purpose: Let CAN traffic of the chip pass through its pads and a bus.
/// Assumptions: The transceivers have no delay, because no local source gives one.
/// Requirements: None
/// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Plans: 35@plans/20270101_023010_examples-gcc-socketcan-dbc.md
/// Reference: infineon-aurix-tc375-lite-kit-usermanual-en, chapter 4, for the standby input
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CanBus {
    /// The first nodes are `outside`, the others are the transceivers.
    wire: CanWire,
    receive: Vec<bool>,
    /// The node of the user, and one that only acknowledges. Both with their last output.
    outside: Vec<(Participant, bool)>,
    node: Option<CanNode>,
    /// Frames of the user that nobody has acknowledged yet.
    pending: usize,
    log: Vec<(SimTime, CanEntry)>,
    /// Entries that were dropped from the front of `log`.
    dropped: u64,
}

impl CanBus {
    /// Pins per transceiver: transmit input, receive output, standby input.
    pub(crate) const PINS: usize = 3;
    pub(crate) const TXD: usize = 0;
    pub(crate) const RXD: usize = 1;
    pub(crate) const STANDBY: usize = 2;

    /// One entry per transceiver, true when it has a standby input. That input has a pull-up, so
    /// the transceiver starts in standby.
    pub(crate) fn new(standby: &[bool]) -> Self {
        let chip = standby.iter().map(|standby| Transceiver {
            standby: *standby,
            ..Transceiver::default()
        });
        let all: Vec<_> = std::iter::repeat_n(Transceiver::default(), OUTSIDE)
            .chain(chip)
            .collect();
        CanBus {
            wire: CanWire::new(&all),
            receive: vec![true; all.len()],
            outside: Vec::new(),
            node: None,
            pending: 0,
            log: Vec::new(),
            dropped: 0,
        }
    }

    /// Connects the node of the user.
    pub(crate) fn join(&mut self, now: SimTime, node: CanNode) -> Result<(), String> {
        if self.node.is_some() {
            return Err("has an outside node already".to_owned());
        }
        let rate = node.bit_rate;
        let first = Participant::new(now, node.config());
        let first = first.ok_or_else(|| format!("has no bit timing for {rate} bit/s"))?;
        let second = Participant::new(now, node.config()).filter(|_| node.crowd && !node.silent);
        let nodes = std::iter::once(first).chain(second);
        self.outside = nodes.map(|p| (p, true)).collect();
        self.node = Some(node);
        Ok(())
    }
    /// Queues a frame of the user.
    pub(crate) fn send(&mut self, now: SimTime, frame: CanFrame) -> Result<(), String> {
        self.accepts(&frame)?;
        if let Some((user, _)) = self.outside.first_mut() {
            user.send(now, frame);
            self.pending += 1;
        }
        Ok(())
    }
    /// Whether the node of the user can send a frame.
    pub fn accepts(&self, frame: &CanFrame) -> Result<(), String> {
        let node = self.node.ok_or("no outside node is on the CAN bus")?;
        if node.silent {
            return Err("the outside node on the CAN bus is silent".to_owned());
        }
        if frame.is_fd() && node.data_rate.is_none() {
            return Err("the outside node on the CAN bus has no CAN FD data rate".to_owned());
        }
        Ok(())
    }
    /// The node that stands for the outside, if one has joined.
    pub fn node(&self) -> Option<CanNode> {
        self.node
    }
    /// Frames of the user that are not on the bus yet.
    pub fn pending(&self) -> usize {
        self.pending
    }
    /// What the node of the user saw. The oldest entries of a long run are gone.
    pub fn log(&self) -> &[(SimTime, CanEntry)] {
        &self.log
    }
    /// The entries from number `from` on, how many of them are gone, and the next number.
    pub fn since(&self, from: u64) -> (&[(SimTime, CanEntry)], u64, u64) {
        let skip = from.saturating_sub(self.dropped);
        let skip = usize::try_from(skip).unwrap_or(usize::MAX);
        let entries = self.log.get(skip..).unwrap_or_default();
        let lost = self.dropped.saturating_sub(from);
        (entries, lost, self.dropped + self.log.len() as u64)
    }

    fn note(&mut self, events: Vec<(SimTime, ParticipantEvent)>) {
        for (time, event) in events {
            let entry = match event {
                ParticipantEvent::Received(f) => CanEntry::Received(f),
                ParticipantEvent::Sent(f) => {
                    self.pending = self.pending.saturating_sub(1);
                    CanEntry::Sent(f)
                }
                ParticipantEvent::Error(e) => CanEntry::Error(e),
                ParticipantEvent::BusOff => CanEntry::BusOff,
            };
            self.log.push((time, entry));
        }
        if self.log.len() > LOG_LIMIT {
            // A quarter at once, because every drop moves the rest.
            let old = LOG_LIMIT / 4;
            self.log.drain(..old);
            self.dropped += old as u64;
        }
    }
}

impl Part for CanBus {
    fn input(&mut self, now: SimTime, pin: usize, level: Option<bool>) {
        let node = OUTSIDE + pin / Self::PINS;
        // Both inputs have a pull-up in the transceiver.
        let high = level.unwrap_or(true);
        match pin % Self::PINS {
            Self::TXD => self.wire.set_txd(now, node, high),
            Self::STANDBY => self.wire.set_standby(now, node, high),
            _ => {}
        }
    }
    fn output(&self, pin: usize) -> Drive {
        match pin % Self::PINS {
            Self::RXD => {
                Drive::strong(self.receive.get(OUTSIDE + pin / Self::PINS) != Some(&false))
            }
            _ => Drive::weak(true),
        }
    }
    fn next_event(&self) -> Option<SimTime> {
        let outside = self.outside.iter().filter_map(|(p, _)| p.next_event());
        outside.chain(self.wire.next_event()).min()
    }
    fn advance(&mut self, now: SimTime) {
        loop {
            for (node, recessive) in self.wire.advance(now) {
                if let Some(level) = self.receive.get_mut(node) {
                    *level = recessive;
                }
                if let Some((user, _)) = self.outside.get_mut(node) {
                    user.input(now, recessive);
                }
            }
            for (node, (user, output)) in self.outside.iter_mut().enumerate() {
                if user.next_event().is_some_and(|at| at <= now) {
                    user.advance(now);
                }
                if user.output() != *output {
                    *output = user.output();
                    self.wire.set_txd(now, node, *output);
                }
            }
            // Both nodes see the same bus, so one log is enough.
            let mut logs = self.outside.iter_mut().map(|(user, _)| user.take_log());
            let events = logs.next().unwrap_or_default();
            logs.for_each(drop);
            self.note(events);
            // Without delays one change can cause the next at the same time.
            if self.next_event().is_none_or(|at| at > now) {
                return;
            }
        }
    }
}
