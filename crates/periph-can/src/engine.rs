//! Bit-level CAN protocol engine: bit timing, arbitration, acknowledgement and error frames.

use crate::confine::{CanError, Confinement};
use crate::decode::{Decoder, FdFormat, Step};
use crate::frame::{CanFormat, CanFrame, WireBits};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

/// Bit time segments. The synchronization segment is always one quantum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Segments {
    /// Clock cycles in one time quantum.
    pub quantum: u32,
    /// Propagation segment and phase segment 1, in quanta.
    pub segment1: u32,
    /// Phase segment 2, in quanta.
    pub segment2: u32,
    pub jump_width: u32,
}

impl Segments {
    /// Cycles from the start of a bit to its sample point.
    fn sample(&self) -> u64 {
        u64::from(self.quantum) * (1 + u64::from(self.segment1))
    }
    fn tail(&self) -> u64 {
        u64::from(self.quantum) * u64::from(self.segment2)
    }
    fn jump(&self) -> u64 {
        u64::from(self.quantum) * u64::from(self.jump_width)
    }
    /// Cycles in one bit.
    pub fn bit(&self) -> u64 {
        self.sample() + self.tail()
    }
}

/// Transmitter delay compensation, in clock cycles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compensation {
    /// Measured delay to secondary sample point.
    pub offset: u32,
    /// A measurement that gives an earlier secondary sample point is ignored.
    pub window: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FdLink {
    pub format: FdFormat,
    pub data: Segments,
    pub compensation: Option<Compensation>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineMode {
    /// Bus monitoring: the pin stays recessive, and the node sees its own dominant bits.
    pub silent: bool,
    /// The node hears only itself and needs no acknowledgement.
    pub loopback: bool,
    /// Acknowledges frames, but sends neither frames nor flags.
    pub restricted: bool,
    /// Two more recessive bits after an own frame.
    pub pause: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineConfig {
    pub nominal: Segments,
    /// `None` for a node that takes part in classic traffic only.
    pub fd: Option<FdLink>,
    pub mode: EngineMode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineEvent {
    /// The SOF bit was sampled.
    Started {
        transmitter: bool,
    },
    ArbitrationLost,
    /// A transmitted frame is valid: EOF ended without error.
    Transmitted,
    /// A received frame is valid.
    Received(CanFrame),
    Error {
        error: CanError,
        transmitter: bool,
        /// In the data phase of a frame with bit rate switch.
        fast: bool,
    },
    /// An error raised an error counter, or would have without restricted operation.
    Counted,
    /// A recessive `res` bit. The node waits for an idle bus.
    Exception,
    BusOff,
    /// Bus-off ended and the node is error-active again.
    Recovered,
    /// The node takes part in the bus.
    Synchronized,
    Idle,
}

/// Role of a node on the bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Synchronizing,
    Idle,
    Receiver,
    Transmitter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Stopped,
    /// Counts sequences of 11 recessive bits. `since` is the start of the current recessive
    /// level, so a quiet bus needs one timer for the whole wait.
    Waiting {
        since: Option<u64>,
        done: u32,
        need: u32,
    },
    Idle,
    /// SOF to the CRC field.
    Frame,
    /// CRC delimiter (0), ACK slot (1), ACK delimiter (2), EOF (3 to 9).
    Tail(u8),
    /// Six dominant bits: active error flag or overload flag.
    ActiveFlag {
        left: u8,
    },
    /// Ends after six equal bits. `run` counts them.
    PassiveFlag {
        run: u8,
        last: bool,
    },
    /// Recessive after a flag, until the bus is recessive too. `dominant` counts bits.
    AfterFlag {
        dominant: u16,
    },
    /// Recessive bits seen of the 8 in the delimiter.
    Delimiter(u8),
    Intermission(u8),
    /// Recessive bits still to send before the next own frame.
    Hold(u8),
}

/// The frame being sent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Outgoing {
    bits: Vec<bool>,
    position: usize,
    /// Last destuffed position of the arbitration field.
    arbitration: usize,
    /// Position of the `res` bit, whose edge measures the transmitter delay.
    res: Option<usize>,
}

impl Outgoing {
    fn new(frame: &CanFrame) -> Self {
        let WireBits { bits, brs } = frame.encode();
        Outgoing {
            bits,
            position: 0,
            arbitration: if frame.extended { 32 } else { 12 },
            res: brs.map(|b| b - 1),
        }
    }
    fn level(&self) -> bool {
        self.bits.get(self.position).copied().unwrap_or(true)
    }
}

/// Sequences of 11 recessive bits after bus-off. Bosch M_CAN manual; not available locally.
const RECOVERY: u32 = 129;
const IDLE_BITS: u64 = 11;
/// Level changes kept for the secondary sample point.
const HISTORY: usize = 32;

/// Purpose: One CAN node at bit level, driven by a timer and by edges on its receive input.
/// Rationale: Times are cycles of the CAN clock, as in hardware. A timer is set only for a sample
/// point, or for a bit start that changes the output. An idle bus needs no timer.
/// Assumptions: The caller calls `timer` at `next_timer`, and before an edge of a later cycle.
/// Constraints: The caller reads `output` after each call and passes level changes to `input`.
/// Requirements: None
/// Plans: 77@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: e200-rs crates/sim-peripherals/src/comms/can/engine.rs
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BitEngine {
    pub errors: Confinement,
    config: Option<EngineConfig>,
    phase: Phase,
    /// Cycle in which the current bit began.
    bit_start: u64,
    /// Cycle in which the next bit begins, valid after the sample point.
    next_start: u64,
    sampled: bool,
    /// Only one synchronization is allowed between two sample points.
    synced: bool,
    last_sample: bool,
    /// The data bit rate is active.
    fast: bool,
    /// Level of the receive input. `true` is recessive.
    level: bool,
    driven: bool,
    pending: Option<CanFrame>,
    /// Empty for a receiver.
    outgoing: Option<Outgoing>,
    was_transmitter: bool,
    decoder: Decoder,
    crc_ok: bool,
    overload: bool,
    /// ACK error of an error-passive transmitter, which counts only if a dominant bit follows.
    deferred_ack: bool,
    history: VecDeque<(u64, bool)>,
    /// Sent bits that wait for their secondary sample point.
    unchecked: VecDeque<(u64, bool)>,
    res_start: Option<u64>,
    /// Secondary sample point, in cycles after the start of a bit.
    secondary: u32,
    #[serde(skip)]
    events: Vec<EngineEvent>,
}

impl Default for BitEngine {
    fn default() -> Self {
        BitEngine {
            errors: Confinement::default(),
            config: None,
            phase: Phase::Stopped,
            bit_start: 0,
            next_start: 0,
            sampled: true,
            synced: false,
            last_sample: true,
            fast: false,
            level: true,
            driven: true,
            pending: None,
            outgoing: None,
            was_transmitter: false,
            decoder: Decoder::default(),
            crc_ok: false,
            overload: false,
            deferred_ack: false,
            history: VecDeque::new(),
            unchecked: VecDeque::new(),
            res_start: None,
            secondary: 0,
            events: Vec::new(),
        }
    }
}

impl BitEngine {
    /// Starts bus integration. The node joins after 11 recessive bits, or after the recovery
    /// sequence when it is bus-off.
    pub fn start(&mut self, now: u64, config: EngineConfig) {
        self.stop();
        self.config = Some(config);
        self.wait_for_idle();
        self.resume_waiting(now);
    }

    /// Stops at once and releases the bus. Counters are kept.
    pub fn stop(&mut self) {
        *self = BitEngine {
            errors: self.errors,
            level: self.level,
            secondary: self.secondary,
            ..Default::default()
        };
    }

    /// Changes the mode of a running engine.
    pub fn set_mode(&mut self, mode: EngineMode) {
        if let Some(config) = &mut self.config {
            config.mode = mode;
        }
    }

    fn mode(&self) -> EngineMode {
        self.config.map(|c| c.mode).unwrap_or_default()
    }

    /// Level on the transmit pin. `true` is recessive.
    pub fn output(&self) -> bool {
        self.driven || self.mode().silent
    }
    pub fn level(&self) -> bool {
        self.level
    }
    pub fn is_stopped(&self) -> bool {
        self.phase == Phase::Stopped
    }
    pub fn is_idle(&self) -> bool {
        self.phase == Phase::Idle && self.sampled
    }
    pub fn activity(&self) -> Activity {
        match self.phase {
            Phase::Stopped | Phase::Waiting { .. } => Activity::Synchronizing,
            Phase::Idle | Phase::Intermission(_) | Phase::Hold(_) => Activity::Idle,
            _ if self.outgoing.is_some() || self.was_transmitter => Activity::Transmitter,
            _ => Activity::Receiver,
        }
    }
    /// Secondary sample point of the last frame with delay compensation, in clock cycles.
    pub fn secondary_sample_point(&self) -> u32 {
        self.secondary
    }

    /// Sequences of 11 recessive bits counted since bus-off recovery began.
    pub fn recovery_count(&self, now: u64) -> Option<u32> {
        match self.phase {
            Phase::Waiting { since, done, need } if self.errors.bus_off => {
                Some(self.sequences(since, done, need, now))
            }
            _ => None,
        }
    }

    /// Sets or clears the frame to send at the next opportunity.
    pub fn offer(&mut self, now: u64, frame: Option<CanFrame>) {
        let mode = self.mode();
        self.pending = frame.filter(|_| !mode.silent && !mode.restricted || mode.loopback);
        if self.is_idle() {
            let q = u64::from(self.segments().quantum.max(1));
            self.next_start = self.next_start.max((now / q + 1) * q);
        }
    }

    pub fn take_events(&mut self) -> Vec<EngineEvent> {
        std::mem::take(&mut self.events)
    }

    /// Bit timing of the active bit rate.
    fn segments(&self) -> Segments {
        let fast = self.config.and_then(|c| c.fd).filter(|_| self.fast);
        let nominal = self.config.map(|c| c.nominal);
        fast.map(|fd| fd.data).or(nominal).unwrap_or(Segments {
            quantum: 1,
            segment1: 1,
            segment2: 1,
            jump_width: 1,
        })
    }

    fn compensation(&self) -> Option<Compensation> {
        let config = self.config.filter(|c| !c.mode.loopback)?;
        self.outgoing.as_ref().and(config.fd?.compensation)
    }

    /// The cycle in which the engine must be called next, if no edge comes first.
    pub fn next_timer(&self) -> Option<u64> {
        let s = self.segments();
        match self.phase {
            Phase::Stopped => None,
            Phase::Waiting { since, done, need } => {
                let bits = IDLE_BITS * u64::from(need.saturating_sub(done)) - 1;
                since.map(|t| t + bits * s.bit() + s.sample())
            }
            _ if !self.sampled => Some(self.bit_start + s.sample()),
            Phase::Idle if self.pending.is_none() => None,
            _ if self.next_level() != self.driven => Some(self.next_start),
            _ => Some(self.next_start + s.sample()),
        }
    }

    /// Handles the timer that `next_timer` announced.
    pub fn timer(&mut self, now: u64) {
        let Some(at) = self.next_timer().filter(|&at| at <= now) else {
            return;
        };
        if let Phase::Waiting { .. } = self.phase {
            return self.joined(at);
        }
        if self.sampled {
            self.begin_bit(self.next_start);
            self.drive();
        }
        if at >= self.bit_start + self.segments().sample() {
            self.sample_at(at);
        }
    }

    /// The level of the receive input changed.
    pub fn input(&mut self, now: u64, level: bool) {
        if level == self.level {
            return;
        }
        self.level = level;
        if self.mode().loopback {
            return;
        }
        if self.compensation().is_some() {
            if self.history.len() == HISTORY {
                self.history.pop_front();
            }
            self.history.push_back((now, level));
            if !level {
                self.measure(now);
            }
        }
        if let Phase::Waiting { since, done, need } = self.phase {
            self.phase = Phase::Waiting {
                done: self.sequences(since, done, need, now.saturating_sub(1)),
                since: level.then_some(now),
                need,
            };
        } else if !level {
            self.synchronize(now);
        }
    }

    fn measure(&mut self, now: u64) {
        let (Some(start), Some(c)) = (self.res_start, self.compensation()) else {
            return;
        };
        let delay = u32::try_from(now.saturating_sub(start)).unwrap_or(u32::MAX);
        let point = delay.saturating_add(c.offset);
        if point >= c.window {
            self.secondary = point.min(127);
            self.res_start = None;
        }
    }

    fn sequences(&self, since: Option<u64>, done: u32, need: u32, now: u64) -> u32 {
        let s = self.segments();
        let first = since.map(|t| t + s.sample());
        let bits = match first {
            Some(first) if now >= first => (now - first) / s.bit() + 1,
            _ => 0,
        };
        let more = u32::try_from(bits / IDLE_BITS).unwrap_or(u32::MAX);
        done.saturating_add(more).min(need.saturating_sub(1))
    }

    /// Hard synchronization and resynchronization on a recessive-to-dominant edge.
    fn synchronize(&mut self, edge: u64) {
        let s = self.segments();
        let quantum = u64::from(s.quantum.max(1));
        let idle = self.phase == Phase::Idle;
        if self.sampled && !idle && edge > self.next_start && self.next_level() == self.driven {
            // The bit start needed no timer, so it is caught up here.
            self.begin_bit(self.next_start);
        }
        let hard = match self.phase {
            Phase::Stopped => return,
            Phase::Idle | Phase::Hold(_) | Phase::Intermission(2) => true,
            Phase::Frame => self.outgoing.is_none() && self.decoder.expects_res(),
            _ => false,
        };
        if hard {
            // A node that has begun its own SOF keeps its timing.
            if self.driven && (self.sampled || !self.synced) {
                let edge = if idle { edge - edge % quantum } else { edge };
                self.begin_bit(edge);
                self.synced = true;
            }
            return;
        }
        if self.synced || !self.last_sample || self.fast && self.outgoing.is_some() {
            return;
        }
        if self.sampled {
            // Early edge, in phase segment 2: end this bit sooner.
            let early = self.next_start.saturating_sub(edge);
            self.next_start -= early.min(s.jump());
            self.synced = true;
        } else if edge >= self.bit_start + quantum && self.driven {
            // Late edge: lengthen phase segment 1, on the quantum grid of this bit.
            let late = (edge - self.bit_start) / quantum * quantum;
            self.bit_start += late.min(s.jump());
            self.synced = true;
        }
    }

    fn begin_bit(&mut self, at: u64) {
        self.bit_start = at;
        self.sampled = false;
    }

    /// Puts the level of the bit that begins now on the bus.
    fn drive(&mut self) {
        if self.phase == Phase::Idle {
            self.outgoing = self.pending.as_ref().map(Outgoing::new);
        }
        self.driven = self.next_level();
        let res = self
            .outgoing
            .as_ref()
            .is_some_and(|o| self.phase == Phase::Frame && o.res == Some(o.position) && !self.fast);
        if res && let Some(c) = self.compensation() {
            self.res_start = Some(self.bit_start);
            self.secondary = c.offset.min(127);
        }
    }

    /// Level this node drives in the bit that begins next.
    fn next_level(&self) -> bool {
        match self.phase {
            Phase::Idle => self.pending.is_none(),
            Phase::Frame => self.outgoing.as_ref().is_none_or(Outgoing::level),
            // ACK slot: a receiver confirms a correct CRC.
            Phase::Tail(1) => self.outgoing.is_some() || !self.crc_ok,
            Phase::ActiveFlag { .. } => false,
            _ => true,
        }
    }

    fn sample_at(&mut self, at: u64) {
        let mode = self.mode();
        let bit = match mode {
            _ if mode.loopback => self.driven,
            _ if mode.silent => self.level && self.driven,
            _ => self.level,
        };
        self.sampled = true;
        self.synced = false;
        self.sample(bit, at);
        self.last_sample = bit;
        // A change of the bit rate takes effect at the sample point.
        self.next_start = at + self.segments().tail();
        self.resume_waiting(self.next_start);
    }

    fn resume_waiting(&mut self, from: u64) {
        let recessive = self.level || self.mode().loopback;
        if let Phase::Waiting { since, .. } = &mut self.phase
            && since.is_none()
            && recessive
        {
            *since = Some(from);
        }
    }

    fn wait_for_idle(&mut self) {
        self.phase = Phase::Waiting {
            since: None,
            done: 0,
            need: if self.errors.bus_off { RECOVERY } else { 1 },
        };
        self.outgoing = None;
        self.was_transmitter = false;
        self.fast = false;
        self.driven = true;
    }

    fn joined(&mut self, at: u64) {
        self.phase = Phase::Idle;
        self.sampled = true;
        self.last_sample = true;
        self.next_start = at + self.segments().tail();
        self.events.push(if self.errors.bus_off {
            self.errors = Confinement::default();
            EngineEvent::Recovered
        } else {
            EngineEvent::Synchronized
        });
    }

    fn sample(&mut self, bit: bool, at: u64) {
        match self.phase {
            Phase::Stopped | Phase::Waiting { .. } => {}
            Phase::Idle => self.sample_idle(bit),
            Phase::Frame => self.sample_frame(bit, at),
            Phase::Tail(n) => self.sample_tail(n, bit),
            Phase::ActiveFlag { left } => {
                self.phase = if left > 1 {
                    Phase::ActiveFlag { left: left - 1 }
                } else {
                    Phase::AfterFlag { dominant: 0 }
                };
                if bit {
                    self.flag_error();
                }
            }
            Phase::PassiveFlag { run, last } => {
                let run = if run > 0 && last == bit { run + 1 } else { 1 };
                self.phase = if run >= 6 {
                    Phase::AfterFlag { dominant: 0 }
                } else {
                    Phase::PassiveFlag { run, last: bit }
                };
                if !bit && self.deferred_ack {
                    self.deferred_ack = false;
                    self.count_tx_error();
                }
            }
            Phase::AfterFlag { .. } if bit => self.phase = Phase::Delimiter(1),
            Phase::AfterFlag { dominant } => {
                let dominant = dominant.saturating_add(1);
                self.phase = Phase::AfterFlag { dominant };
                // First dominant bit after a receiver's flag, and every eighth one.
                if dominant == 1 && !self.overload && !self.was_transmitter {
                    self.count_rx_error(8);
                }
                if dominant.is_multiple_of(8) {
                    self.flag_error();
                }
            }
            Phase::Delimiter(n) => match (bit, n) {
                (true, 7..) => self.phase = Phase::Intermission(0),
                (true, n) => self.phase = Phase::Delimiter(n + 1),
                (false, 7..) => self.start_overload(),
                (false, _) => self.fail(CanError::Form),
            },
            Phase::Intermission(n) => match (bit, n) {
                (true, 2..) => self.end_intermission(),
                (true, n) => self.phase = Phase::Intermission(n + 1),
                (false, 2..) => self.start_of_frame(true),
                (false, _) => self.start_overload(),
            },
            Phase::Hold(left) => match (bit, left) {
                (true, 2..) => self.phase = Phase::Hold(left - 1),
                (true, _) => self.phase = Phase::Idle,
                (false, _) => self.start_of_frame(false),
            },
        }
    }

    fn end_intermission(&mut self) {
        self.events.push(EngineEvent::Idle);
        self.phase = match (self.was_transmitter, self.errors.passive()) {
            (true, true) => Phase::Hold(8),
            (true, false) if self.mode().pause => Phase::Hold(2),
            _ => Phase::Idle,
        };
        self.was_transmitter = false;
    }

    fn sample_idle(&mut self, bit: bool) {
        if !bit {
            self.start_of_frame(self.driven);
        } else if !self.driven {
            // The SOF did not reach the bus.
            self.begin_reception();
            self.fail(CanError::Bit0);
        }
    }

    fn begin_reception(&mut self) {
        let fd = self.config.and_then(|c| c.fd).map(|fd| fd.format);
        self.decoder = Decoder::new(fd);
        self.crc_ok = false;
        self.overload = false;
        self.deferred_ack = false;
        self.was_transmitter = false;
        self.fast = false;
        self.history.clear();
        self.unchecked.clear();
        self.res_start = None;
    }

    /// SOF was sampled. With `join`, a node with a pending frame takes part in the arbitration
    /// and sends its first identifier bit next.
    fn start_of_frame(&mut self, join: bool) {
        if join {
            self.outgoing = self.pending.as_ref().map(Outgoing::new);
        }
        if let Some(out) = &mut self.outgoing {
            out.position = 1;
        }
        self.begin_reception();
        self.phase = Phase::Frame;
        self.events.push(EngineEvent::Started {
            transmitter: self.outgoing.is_some(),
        });
        // A dominant first bit cannot violate a rule.
        let _ = self.decoder.push(false);
    }

    fn sample_frame(&mut self, bit: bool, at: u64) {
        let compensated = self.fast && self.compensation().is_some();
        let mut bit = bit;
        if let Some(out) = &mut self.outgoing {
            let sent = out.level();
            out.position += 1;
            let arbitrating = self.decoder.position() <= out.arbitration;
            if compensated {
                let point = self.bit_start + u64::from(self.secondary);
                self.unchecked.push_back((point, sent));
                if let Some(error) = self.check_secondary(at) {
                    return self.fail(error);
                }
                bit = sent;
            } else if sent != bit {
                let stuff_bit = self.decoder.expects_stuff_bit();
                match (sent, arbitrating, stuff_bit) {
                    (true, true, false) => {
                        self.outgoing = None;
                        self.events.push(EngineEvent::ArbitrationLost);
                    }
                    // CAN 2.0B, rule 3 exception 2: this stuff error does not count.
                    (true, true, true) => return self.fail_uncounted(CanError::Stuff),
                    (true, ..) => return self.fail(CanError::Bit1),
                    (false, ..) => return self.fail(CanError::Bit0),
                }
            }
        }
        match self.decoder.push(bit) {
            Ok(Step::More) => {}
            Ok(Step::RateSwitch) => self.fast = true,
            Ok(Step::Exception) => {
                self.events.push(EngineEvent::Exception);
                self.wait_for_idle();
            }
            Ok(Step::Done { crc_ok }) => {
                self.crc_ok = crc_ok;
                self.phase = Phase::Tail(0);
            }
            Err(error) => self.fail(error),
        }
    }

    /// Compares sent bits with the bus at their secondary sample points up to `now`.
    fn check_secondary(&mut self, now: u64) -> Option<CanError> {
        while let Some(&(point, sent)) = self.unchecked.front().filter(|u| u.0 <= now) {
            self.unchecked.pop_front();
            if self.level_at(point) != sent {
                return Some(if sent { CanError::Bit1 } else { CanError::Bit0 });
            }
        }
        None
    }

    fn level_at(&self, at: u64) -> bool {
        let mut level = self.level;
        for &(t, after) in self.history.iter().rev() {
            if t <= at {
                return after;
            }
            level = !after;
        }
        level
    }

    fn sample_tail(&mut self, n: u8, bit: bool) {
        let transmitter = self.outgoing.is_some();
        let loopback = self.mode().loopback;
        match n {
            0 => {
                // With delay compensation the last CRC bits may still arrive here.
                let late = self.fast && self.compensation().is_some();
                if !bit && !late {
                    return self.fail(CanError::Form);
                }
                self.fast = false;
            }
            1 if bit && transmitter && !loopback => return self.fail(CanError::Ack),
            1 if bit && !transmitter && self.crc_ok => return self.fail(CanError::Bit0),
            2 if !bit => return self.fail(CanError::Form),
            2 if !self.crc_ok => return self.fail(CanError::Crc),
            3..=8 if !bit => return self.fail(CanError::Form),
            9 if !bit && transmitter => return self.fail(CanError::Form),
            _ => {}
        }
        // A receiver accepts after the sixth EOF bit, a transmitter after the last one.
        if n == 8 && (!transmitter || loopback) {
            if !transmitter && !self.mode().restricted {
                self.errors.rx_ok();
            }
            self.events
                .push(EngineEvent::Received(self.decoder.frame()));
        }
        if n < 9 {
            self.phase = Phase::Tail(n + 1);
            return;
        }
        if transmitter {
            self.errors.tx_ok();
            self.events.push(EngineEvent::Transmitted);
        }
        self.was_transmitter = transmitter;
        self.outgoing = None;
        if bit {
            self.phase = Phase::Intermission(0);
        } else {
            self.start_overload();
        }
    }

    fn count_tx_error(&mut self) {
        self.events.push(EngineEvent::Counted);
        if !self.mode().restricted && self.errors.tx_error(8) {
            self.wait_for_idle();
            self.events.push(EngineEvent::BusOff);
        }
    }

    fn count_rx_error(&mut self, by: u16) {
        self.events.push(EngineEvent::Counted);
        if !self.mode().restricted {
            self.errors.rx_error(by);
        }
    }

    /// Bit error in a flag, or eight more dominant bits after one.
    fn flag_error(&mut self) {
        if self.was_transmitter {
            self.count_tx_error();
        } else {
            self.count_rx_error(8);
        }
    }

    fn fail(&mut self, error: CanError) {
        let after_own = self.was_transmitter && matches!(self.phase, Phase::Delimiter(_));
        let transmitter = self.outgoing.is_some() || after_own;
        self.deferred_ack = transmitter && error == CanError::Ack && self.errors.passive();
        self.begin_error(error, transmitter);
        if !transmitter {
            self.count_rx_error(1);
        } else if !self.deferred_ack {
            self.count_tx_error();
        }
    }

    fn fail_uncounted(&mut self, error: CanError) {
        self.deferred_ack = false;
        self.begin_error(error, true);
    }

    fn begin_error(&mut self, error: CanError, transmitter: bool) {
        self.events.push(EngineEvent::Error {
            error,
            transmitter,
            fast: self.fast,
        });
        self.fast = false;
        self.overload = false;
        if self.mode().restricted {
            return self.wait_for_idle();
        }
        self.was_transmitter = transmitter;
        self.outgoing = None;
        self.phase = if self.errors.passive() {
            Phase::PassiveFlag {
                run: 0,
                last: false,
            }
        } else {
            Phase::ActiveFlag { left: 6 }
        };
    }

    fn start_overload(&mut self) {
        if self.mode().restricted {
            return self.wait_for_idle();
        }
        self.outgoing = None;
        self.overload = true;
        self.phase = Phase::ActiveFlag { left: 6 };
    }
}

impl EngineConfig {
    /// The format in which this node sends a CAN FD frame.
    pub fn fd_format(&self, brs: bool, esi: bool) -> Option<CanFormat> {
        self.fd.map(|fd| CanFormat::Fd {
            iso: fd.format.iso,
            brs,
            esi,
        })
    }
}
