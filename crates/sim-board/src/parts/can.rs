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

/// Transceivers on one bus. Each connects a transmit and a receive pad of the chip.
///
/// Purpose: Let CAN traffic of the chip pass through its pads and a bus.
/// Assumptions: The transceivers have no delay, because no local source gives one.
/// Requirements: None
/// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: infineon-aurix-tc375-lite-kit-usermanual-en, chapter 4, for the standby input
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CanBus {
    /// Node 0 is the user.
    wire: CanWire,
    receive: Vec<bool>,
    user: Option<Participant>,
    user_output: bool,
    log: Vec<(SimTime, CanEntry)>,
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
        let all: Vec<_> = std::iter::once(Transceiver::default())
            .chain(chip)
            .collect();
        CanBus {
            wire: CanWire::new(&all),
            receive: vec![true; all.len()],
            user: None,
            user_output: true,
            log: Vec::new(),
        }
    }

    /// Connects the node of the user. Returns false when it cannot make this bit rate.
    pub(crate) fn join(&mut self, now: SimTime, config: ParticipantConfig) -> bool {
        self.user = Participant::new(now, config);
        self.user.is_some()
    }
    /// Returns false when the user has no node on the bus.
    pub(crate) fn send(&mut self, now: SimTime, frame: CanFrame) -> bool {
        let Some(user) = &mut self.user else {
            return false;
        };
        user.send(now, frame);
        true
    }
    pub fn log(&self) -> &[(SimTime, CanEntry)] {
        &self.log
    }
}

impl Part for CanBus {
    fn input(&mut self, now: SimTime, pin: usize, level: Option<bool>) {
        let node = 1 + pin / Self::PINS;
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
            Self::RXD => Drive::strong(self.receive.get(1 + pin / Self::PINS) != Some(&false)),
            _ => Drive::weak(true),
        }
    }
    fn next_event(&self) -> Option<SimTime> {
        let user = self.user.as_ref().and_then(Participant::next_event);
        [self.wire.next_event(), user].into_iter().flatten().min()
    }
    fn advance(&mut self, now: SimTime) {
        loop {
            for (node, recessive) in self.wire.advance(now) {
                if let Some(level) = self.receive.get_mut(node) {
                    *level = recessive;
                }
                if let (0, Some(user)) = (node, &mut self.user) {
                    user.input(now, recessive);
                }
            }
            if let Some(user) = &mut self.user {
                if user.next_event().is_some_and(|at| at <= now) {
                    user.advance(now);
                }
                if user.output() != self.user_output {
                    self.user_output = user.output();
                    self.wire.set_txd(now, 0, self.user_output);
                }
                let log = user.take_log().into_iter().map(|(time, event)| {
                    let entry = match event {
                        ParticipantEvent::Received(f) => CanEntry::Received(f),
                        ParticipantEvent::Sent(f) => CanEntry::Sent(f),
                        ParticipantEvent::Error(e) => CanEntry::Error(e),
                        ParticipantEvent::BusOff => CanEntry::BusOff,
                    };
                    (time, entry)
                });
                self.log.extend(log);
            }
            // Without delays one change can cause the next at the same time.
            if self.next_event().is_none_or(|at| at > now) {
                return;
            }
        }
    }
}
