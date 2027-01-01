//! Recorded levels of nets, and what can be measured in them.

use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_nets::{Logic, NetState, NetValue};
use std::fmt;

/// What a net showed from one change to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Level {
    Low,
    High,
    HighZ,
    Unknown,
    /// Drivers fight, so the level is not known.
    Contention,
    /// Microvolts.
    Analog(i64),
}

impl Level {
    pub fn known(self) -> Option<bool> {
        match self {
            Level::Low => Some(false),
            Level::High => Some(true),
            _ => None,
        }
    }
}

impl From<NetState> for Level {
    fn from(state: NetState) -> Self {
        match state.value {
            _ if state.contention => Level::Contention,
            NetValue::Analog(uv) => Level::Analog(uv),
            NetValue::Digital(Logic::Low) => Level::Low,
            NetValue::Digital(Logic::High) => Level::High,
            NetValue::Digital(Logic::HighZ) => Level::HighZ,
            NetValue::Digital(Logic::Unknown) => Level::Unknown,
        }
    }
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Level::Low => f.pad("low"),
            Level::High => f.pad("high"),
            Level::HighZ => f.pad("floating"),
            Level::Unknown => f.pad("unknown"),
            Level::Contention => f.pad("contention"),
            Level::Analog(uv) => f.pad(&crate::quantity::volts(*uv)),
        }
    }
}

/// The levels of one net since the recording began.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wave {
    pub name: String,
    pub start: SimTime,
    pub initial: Level,
    /// Changes in time order. Several at one time are kept: the last one holds.
    pub changes: Vec<(SimTime, Level)>,
}

/// Averages over the whole periods between the first and the last rising edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Periods {
    pub count: u64,
    /// From the first to the last rising edge, in picoseconds.
    pub total_ps: u64,
    /// High time in it.
    pub high_ps: u64,
}

impl Periods {
    pub fn period_ps(&self) -> f64 {
        self.total_ps as f64 / self.count as f64
    }
    pub fn hertz(&self) -> f64 {
        1e12 / self.period_ps()
    }
    /// High part of the period, 0 to 1.
    pub fn duty(&self) -> f64 {
        self.high_ps as f64 / self.total_ps as f64
    }
}

impl Wave {
    pub fn new(name: impl Into<String>, start: SimTime, initial: Level) -> Self {
        Wave {
            name: name.into(),
            start,
            initial,
            changes: Vec::new(),
        }
    }

    /// The level after everything that happened at `time`.
    pub fn at(&self, time: SimTime) -> Option<Level> {
        if time < self.start {
            return None;
        }
        let n = self.changes.partition_point(|(t, _)| *t <= time);
        Some(n.checked_sub(1).map_or(self.initial, |n| self.changes[n].1))
    }

    pub fn last(&self) -> Level {
        self.changes.last().map_or(self.initial, |c| c.1)
    }

    /// The settled levels in `[from, to)` with their begin and end. Levels that lasted for no
    /// time are left out.
    pub fn runs(&self, from: SimTime, to: SimTime) -> Vec<(SimTime, SimTime, Level)> {
        let from = from.max(self.start);
        let mut out: Vec<(SimTime, SimTime, Level)> = Vec::new();
        let mut push = |begin: SimTime, end: SimTime, level| {
            if begin >= end {
                return;
            }
            match out.last_mut() {
                Some(last) if last.2 == level => last.1 = end,
                _ => out.push((begin, end, level)),
            }
        };
        let (mut begin, mut level) = (from, self.at(from).unwrap_or(self.initial));
        let first = self.changes.partition_point(|(t, _)| *t <= from);
        for (time, next) in &self.changes[first..] {
            if *time >= to {
                break;
            }
            push(begin, *time, level);
            (begin, level) = (*time, *next);
        }
        push(begin, to, level);
        out
    }

    /// Edges between low and high in `(from, to)`, with the new level.
    pub fn edges(&self, from: SimTime, to: SimTime) -> Vec<(SimTime, bool)> {
        let runs = self.runs(from, to);
        let pairs = runs.iter().zip(runs.iter().skip(1));
        pairs
            .filter_map(|(a, b)| a.2.known().and(b.2.known()).map(|high| (b.0, high)))
            .collect()
    }

    /// Time at `level` in `[from, to)`, in picoseconds.
    pub fn time_at(&self, level: Level, from: SimTime, to: SimTime) -> u64 {
        let runs = self.runs(from, to);
        let at = runs.iter().filter(|r| r.2 == level);
        at.map(|r| r.1.0 - r.0.0).sum()
    }

    /// Purpose: Measure frequency and duty of a clock or PWM signal.
    /// Rationale: Only whole periods count, so the place of the window in the signal does not
    /// change the result.
    /// Constraints: `None` without a whole period, or when the level was not low or high
    /// throughout, because then the number of edges is not certain.
    /// Requirements: None
    /// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
    pub fn periods(&self, from: SimTime, to: SimTime) -> Option<Periods> {
        let runs = self.runs(from, to);
        if runs.iter().any(|r| r.2.known().is_none()) {
            return None;
        }
        // The first run began before the window.
        let rises: Vec<_> = runs.iter().skip(1).filter(|r| r.2 == Level::High).collect();
        let (first, last) = (rises.first()?.0, rises.last()?.0);
        let count = rises.len() as u64 - 1;
        (count > 0).then(|| Periods {
            count,
            total_ps: last.0 - first.0,
            high_ps: self.time_at(Level::High, first, last),
        })
    }
}

/// Recorded nets. Recording ends for all of them when `limit` changes are stored, so a trace
/// never has a gap.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trace {
    pub waves: Vec<Wave>,
    limit: usize,
    stored: usize,
    full: Option<SimTime>,
}

impl Trace {
    pub const DEFAULT_LIMIT: usize = 10_000_000;

    pub fn new(limit: usize) -> Self {
        Trace {
            waves: Vec::new(),
            limit,
            stored: 0,
            full: None,
        }
    }
    pub fn wave(&self, name: &str) -> Option<&Wave> {
        self.waves.iter().find(|w| w.name == name)
    }
    /// When the memory for changes was used up. Nothing is known from then on.
    pub fn full(&self) -> Option<SimTime> {
        self.full
    }
    pub(crate) fn record(&mut self, wave: usize, time: SimTime, level: Level) {
        let Some(w) = self.waves.get_mut(wave) else {
            return;
        };
        if self.full.is_some() || w.last() == level {
            return;
        }
        if self.stored == self.limit {
            self.full = Some(time);
            return;
        }
        self.stored += 1;
        w.changes.push((time, level));
    }
}

impl Default for Trace {
    fn default() -> Self {
        Self::new(Self::DEFAULT_LIMIT)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wave(changes: &[(u64, Level)]) -> Wave {
        let mut w = Wave::new("x", SimTime(0), Level::Low);
        w.changes = changes.iter().map(|(t, l)| (SimTime(*t), *l)).collect();
        w
    }

    /// High for 25 of 100, from 10 on.
    fn pwm() -> Wave {
        let edges = (0..10).flat_map(|n| [(10 + n * 100, Level::High), (35 + n * 100, Level::Low)]);
        wave(&edges.collect::<Vec<_>>())
    }

    #[test]
    fn frequency_and_duty_use_whole_periods() {
        for (from, to, count) in [(0, 1000, 9), (20, 980, 8), (111, 400, 1)] {
            let p = pwm().periods(SimTime(from), SimTime(to)).unwrap();
            assert_eq!((p.count, p.total_ps), (count, 100 * count));
            assert_eq!(p.high_ps, 25 * count);
            assert!((p.duty() - 0.25).abs() < 1e-12);
            assert!((p.hertz() - 1e10).abs() < 1.0);
        }
        assert_eq!(pwm().periods(SimTime(0), SimTime(110)), None);
    }

    #[test]
    fn an_unknown_level_prevents_a_measurement() {
        let mut w = pwm();
        w.changes.insert(5, (SimTime(220), Level::Contention));
        assert_eq!(w.periods(SimTime(0), SimTime(1000)), None);
        assert!(w.periods(SimTime(300), SimTime(1000)).is_some());
        // The change from contention to low at 235 is no edge.
        let edges = w.edges(SimTime(200), SimTime(300));
        assert_eq!(edges, [(SimTime(210), true)]);
    }

    #[test]
    fn a_level_without_duration_is_no_edge() {
        let w = wave(&[(5, Level::High), (5, Level::Low), (9, Level::High)]);
        assert_eq!(w.edges(SimTime(0), SimTime(20)), [(SimTime(9), true)]);
        assert_eq!(w.at(SimTime(5)), Some(Level::Low));
        assert_eq!(w.time_at(Level::High, SimTime(0), SimTime(20)), 11);
    }

    #[test]
    fn a_full_trace_says_since_when() {
        let mut t = Trace::new(1);
        t.waves.push(wave(&[]));
        t.record(0, SimTime(3), Level::High);
        t.record(0, SimTime(4), Level::High);
        assert_eq!(t.full(), None);
        t.record(0, SimTime(5), Level::Low);
        t.record(0, SimTime(6), Level::High);
        assert_eq!(
            (t.full(), t.waves[0].last()),
            (Some(SimTime(5)), Level::High)
        );
    }
}
