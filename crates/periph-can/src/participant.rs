//! A CAN node outside the chip, for boards and host tools.

use crate::confine::Confinement;
use crate::decode::FdFormat;
use crate::engine::{BitEngine, EngineConfig, EngineEvent, EngineMode, FdLink, Segments};
use crate::frame::CanFrame;
use crate::pace::Pacer;
use crate::state;
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use sim_periph::StateError;
use std::collections::VecDeque;

impl Segments {
    /// Bit timing with the sample point nearest to `sample_percent`. `None` when the clock is not
    /// a multiple of at least 8 of the bit rate.
    pub fn for_rate(clock_hz: u32, bit_rate: u32, sample_percent: u32) -> Option<Self> {
        let cycles = clock_hz.checked_div(bit_rate)?;
        if !clock_hz.is_multiple_of(bit_rate) || cycles < 8 || sample_percent >= 100 {
            return None;
        }
        // As many quanta as divide the bit, up to 80.
        let quanta = (8..=80.min(cycles)).rev().find(|q| cycles % q == 0)?;
        let segment2 = (quanta * (100 - sample_percent) / 100).max(1);
        Some(Segments {
            quantum: cycles / quanta,
            segment1: quanta - 1 - segment2,
            segment2,
            jump_width: segment2,
        })
    }
}

/// Bit rates of a participant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParticipantConfig {
    pub clock_hz: u32,
    pub bit_rate: u32,
    /// Data bit rate of an ISO CAN FD node. `None` for classic traffic only.
    pub data_rate: Option<u32>,
    pub sample_percent: u32,
    /// Listens without acknowledging.
    pub silent: bool,
}

/// What happened to a participant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParticipantEvent {
    Received(CanFrame),
    Sent(CanFrame),
    Error(crate::confine::CanError),
    BusOff,
}

/// Purpose: A complete CAN node with real bits for the board: it arbitrates, acknowledges,
/// repeats disturbed frames and leaves the bus when it is bus-off.
/// Rationale: It uses the engine of the MCMCAN model, so both sides follow one set of rules.
/// Constraints: Frames are sent in the order of `send`. Recovery from bus-off is automatic.
/// Requirements: None
/// Plans: 77@plans/20270101_013114_tricore-emulator-parallel-build.md
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Participant {
    engine: BitEngine,
    pacer: Pacer,
    queue: VecDeque<CanFrame>,
    log: Vec<(SimTime, ParticipantEvent)>,
}

impl Participant {
    /// `None` when the clock cannot produce a bit rate.
    pub fn new(now: SimTime, config: ParticipantConfig) -> Option<Self> {
        let segments =
            |rate| Segments::for_rate(config.clock_hz, rate, config.sample_percent.min(99));
        let fd = match config.data_rate {
            Some(rate) => Some(FdLink {
                format: FdFormat {
                    iso: true,
                    exception: true,
                },
                data: segments(rate)?,
                compensation: None,
            }),
            None => None,
        };
        let mut engine = BitEngine::default();
        engine.start(
            0,
            EngineConfig {
                nominal: segments(config.bit_rate)?,
                fd,
                mode: EngineMode {
                    silent: config.silent,
                    ..Default::default()
                },
            },
        );
        Some(Participant {
            engine,
            pacer: Pacer::new(now, Rate::hz(config.clock_hz.into())?),
            queue: VecDeque::new(),
            log: Vec::new(),
        })
    }

    pub fn send(&mut self, now: SimTime, frame: CanFrame) {
        self.queue.push_back(frame);
        self.settle(now);
    }

    /// Level on the transmit output. `true` is recessive. Read it after each call.
    pub fn output(&self) -> bool {
        self.engine.output()
    }

    /// The receive input has this level. `true` is recessive.
    pub fn input(&mut self, now: SimTime, recessive: bool) {
        self.engine.input(self.pacer.cycle(now), recessive);
        self.settle(now);
    }

    pub fn next_event(&self) -> Option<SimTime> {
        self.pacer.time(self.engine.next_timer()?)
    }

    /// Handles the event due at `now`.
    pub fn advance(&mut self, now: SimTime) {
        self.engine.timer(self.pacer.cycle(now));
        self.settle(now);
    }

    fn settle(&mut self, now: SimTime) {
        for event in self.engine.take_events() {
            let entry = match event {
                EngineEvent::Received(frame) => ParticipantEvent::Received(frame),
                EngineEvent::Transmitted => match self.queue.pop_front() {
                    Some(frame) => ParticipantEvent::Sent(frame),
                    None => continue,
                },
                EngineEvent::Error { error, .. } => ParticipantEvent::Error(error),
                EngineEvent::BusOff => ParticipantEvent::BusOff,
                _ => continue,
            };
            self.log.push((now, entry));
        }
        self.engine
            .offer(self.pacer.cycle(now), self.queue.front().copied());
    }

    pub fn errors(&self) -> Confinement {
        self.engine.errors
    }
    /// Takes the events since the last call, oldest first.
    pub fn take_log(&mut self) -> Vec<(SimTime, ParticipantEvent)> {
        std::mem::take(&mut self.log)
    }

    pub fn save(&self) -> Vec<u8> {
        state::save(self)
    }
    pub fn load(bytes: &[u8]) -> Result<Self, StateError> {
        state::load(bytes, |_| true)
    }
}
