use crate::SimTime;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Causal order of events that share one timestamp. Lower variants run first.
///
/// Purpose: Fix the order of simultaneous events.
/// Rationale: Causes settle before observers: clocks, stimuli, devices, nets, sampling,
/// interrupts, then cores.
/// Reference: e200-rs requirements TIME-005, TIME-019
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Phase {
    Clock,
    Stimulus,
    Device,
    Net,
    Sample,
    Interrupt,
    Core,
}

/// Total order of queued events: time, then phase, then insertion sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct EventKey {
    pub time: SimTime,
    pub phase: Phase,
    pub seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchedError {
    /// The event lies before the current time.
    InPast { now: SimTime, requested: SimTime },
    /// The configured queue limit is reached.
    QueueFull { limit: usize },
    /// Too many events ran without time advancing.
    ZeroTimeLoop { at: SimTime, events: u64 },
}

impl fmt::Display for SchedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InPast { now, requested } => {
                write!(f, "event at {requested} is before the current time {now}")
            }
            Self::QueueFull { limit } => write!(f, "event queue limit of {limit} reached"),
            Self::ZeroTimeLoop { at, events } => {
                write!(f, "{events} events ran at {at} without time advancing")
            }
        }
    }
}
impl std::error::Error for SchedError {}

/// The event queue and the current virtual time.
///
/// `run_until(t)` style loops use [`Scheduler::pop_due`] with an inclusive boundary: events at
/// exactly `t` run, later ones stay queued (TIME-010).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scheduler<E> {
    now: SimTime,
    next_seq: u64,
    queue: BTreeMap<EventKey, E>,
    queue_limit: usize,
    zero_time_limit: u64,
    at_now: u64,
}

impl<E> Scheduler<E> {
    pub fn new(queue_limit: usize, zero_time_limit: u64) -> Self {
        Scheduler {
            now: SimTime::ZERO,
            next_seq: 0,
            queue: BTreeMap::new(),
            queue_limit,
            zero_time_limit,
            at_now: 0,
        }
    }
    pub fn now(&self) -> SimTime {
        self.now
    }
    pub fn len(&self) -> usize {
        self.queue.len()
    }
    pub fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }
    /// Queues an event. The returned key cancels it.
    pub fn schedule(
        &mut self,
        time: SimTime,
        phase: Phase,
        event: E,
    ) -> Result<EventKey, SchedError> {
        if time < self.now {
            return Err(SchedError::InPast {
                now: self.now,
                requested: time,
            });
        }
        if self.queue.len() >= self.queue_limit {
            return Err(SchedError::QueueFull {
                limit: self.queue_limit,
            });
        }
        let key = EventKey {
            time,
            phase,
            seq: self.next_seq,
        };
        self.next_seq += 1;
        self.queue.insert(key, event);
        Ok(key)
    }
    pub fn cancel(&mut self, key: EventKey) -> Option<E> {
        self.queue.remove(&key)
    }
    /// Removes every event that `keep` rejects, for component reset.
    pub fn retain(&mut self, mut keep: impl FnMut(&EventKey, &E) -> bool) {
        self.queue.retain(|k, e| keep(k, e));
    }
    pub fn peek(&self) -> Option<(&EventKey, &E)> {
        self.queue.first_key_value()
    }
    /// Pops the next event at or before `until` and moves time to it.
    pub fn pop_due(&mut self, until: SimTime) -> Result<Option<(EventKey, E)>, SchedError> {
        match self.queue.first_key_value() {
            Some((k, _)) if k.time <= until => {}
            _ => return Ok(None),
        }
        let Some((key, event)) = self.queue.pop_first() else {
            return Ok(None);
        };
        if key.time > self.now {
            self.now = key.time;
            self.at_now = 0;
        }
        self.at_now += 1;
        if self.at_now > self.zero_time_limit {
            let err = SchedError::ZeroTimeLoop {
                at: self.now,
                events: self.at_now,
            };
            self.queue.insert(key, event);
            return Err(err);
        }
        Ok(Some((key, event)))
    }
    /// Moves time forward to `t` once no event is due before it.
    pub fn advance_to(&mut self, t: SimTime) -> Result<(), SchedError> {
        let blocked = self
            .queue
            .first_key_value()
            .is_some_and(|(k, _)| k.time < t);
        if t < self.now || blocked {
            return Err(SchedError::InPast {
                now: self.now,
                requested: t,
            });
        }
        if t > self.now {
            self.now = t;
            self.at_now = 0;
        }
        Ok(())
    }
}
