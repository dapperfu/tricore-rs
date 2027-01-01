use crate::config::{DriverMode, PadConfig, PadDef, Pull, UnresolvedPolicy};
use serde::{Deserialize, Serialize};
use sim_kernel::{SimTime, TimeOverflow};
use sim_nets::{Drive, Level, Logic, NetState, NetValue};
use std::collections::VecDeque;

/// Values on their way through a fixed transport delay, oldest first.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Line<T> {
    queue: VecDeque<(SimTime, T)>,
}

impl<T: Copy> Line<T> {
    fn new() -> Self {
        Line {
            queue: VecDeque::new(),
        }
    }
    /// Takes the newest value due at `now`. Older due values were never visible.
    fn due(&mut self, now: SimTime) -> Option<T> {
        let n = self.queue.partition_point(|(at, _)| *at <= now);
        self.queue.drain(..n).next_back().map(|(_, v)| v)
    }
}

/// What changed in a pad.
#[derive(Debug, Default)]
pub(crate) struct PadDelta {
    pub drive: bool,
    pub level: bool,
    pub analog: bool,
    pub unresolved: bool,
    pub wakes: Vec<SimTime>,
}

/// State of one pad cell.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Pad {
    pub def: PadDef,
    pub config: PadConfig,
    /// Drive computed from the configuration, before the output delay.
    pub target: Drive,
    /// Drive at the pin.
    pub drive: Drive,
    driving: Line<Drive>,
    pub seen: NetState,
    pub analog: Option<i64>,
    /// Set while the enabled input buffer sees no defined level.
    pub unresolved: Option<NetValue>,
    /// Last known output of the input buffer, for hysteresis and hold.
    held: Logic,
    /// Input after the glitch filter.
    filtered: Logic,
    candidate: Option<(SimTime, Logic)>,
    sensing: Line<Logic>,
    /// Input after filter and delay: what peripherals and GPIO data registers see.
    pub level: Logic,
}

impl Pad {
    pub fn new(def: PadDef) -> Self {
        let level = def.electrical.disabled_level;
        Pad {
            config: def.reset,
            def,
            target: Drive::Released,
            drive: Drive::Released,
            driving: Line::new(),
            seen: NetState::FLOATING,
            analog: None,
            unresolved: None,
            held: Logic::Unknown,
            filtered: level,
            candidate: None,
            sensing: Line::new(),
            level,
        }
    }

    /// The select value has no source.
    pub fn select_reserved(&self) -> bool {
        !self.def.sources.is_empty() && !self.def.sources.contains_key(&self.config.select)
    }

    pub fn reset(&mut self) {
        self.config = self.def.reset;
        self.driving = Line::new();
        self.target = self.drive;
        self.candidate = None;
        self.sensing = Line::new();
        self.filtered = self.level;
    }

    /// Purpose: Combine the selected signal, driver mode and pull into one contribution.
    /// Rationale: The pull is weaker than an active driver, so it only shows when the driver is
    /// off or an open drain is released. A reserved select puts a SIUL2 pad in the null state,
    /// with both buffers off. An analog output goes through the analog switch only.
    /// Reference: e200-rs requirements PAD-006, PAD-009, PAD-012
    /// Reference: MPC5744P Reference Manual Rev. 6, pin muxing table, note 1
    fn wanted(&self, signal: Drive, safe_mode: bool) -> Drive {
        let c = &self.config;
        if !self.def.kind.is_signal() {
            return Drive::Released;
        }
        let pull = if c.pull_enable {
            Drive::weak(c.pull == Pull::Up)
        } else {
            Drive::Released
        };
        let Some(source) = self.def.sources.get(&c.select) else {
            return pull;
        };
        let Drive::Active { level, strength } = signal else {
            return pull;
        };
        if let Level::Analog(_) = level {
            let on = c.analog_enable && self.def.electrical.analog;
            return if on { signal } else { pull };
        }
        let enabled = self.def.kind.has_output_driver()
            && c.mode != DriverMode::HighZ
            && (c.output_enable || !source.needs_enable)
            && (c.safe_mode_output || !safe_mode);
        if !enabled {
            return pull;
        }
        let level = match (level, c.invert) {
            (Level::Low, true) => Level::High,
            (Level::High, true) => Level::Low,
            (l, _) => l,
        };
        if c.mode == DriverMode::OpenDrain && level == Level::High {
            return pull;
        }
        Drive::Active { level, strength }
    }

    pub fn update_output(
        &mut self,
        now: SimTime,
        signal: Drive,
        safe_mode: bool,
        delays: bool,
        delta: &mut PadDelta,
    ) -> Result<(), TimeOverflow> {
        let want = self.wanted(signal, safe_mode);
        if want == self.target {
            return Ok(());
        }
        let delay = if delays {
            self.def.electrical.output_delay
        } else {
            0
        };
        let at = now.after(delay)?;
        self.target = want;
        if delay == 0 {
            self.drive = want;
            delta.drive = true;
        } else {
            self.driving.queue.push_back((at, want));
            delta.wakes.push(at);
        }
        Ok(())
    }

    /// Purpose: Pass the net state through the analog switch and the input buffer.
    /// Reference: e200-rs requirements PAD-007, PAD-008, PAD-017, PAD-025, PAD-030
    pub fn update_input(
        &mut self,
        now: SimTime,
        delays: bool,
        delta: &mut PadDelta,
    ) -> Result<(), TimeOverflow> {
        let e = self.def.electrical;
        let switch = self.config.analog_enable && e.analog && self.def.kind.is_signal();
        let analog = e.rails.microvolts(self.seen.value).filter(|_| switch);
        delta.analog |= analog != self.analog;
        self.analog = analog;

        let on = self.config.input_enable && self.def.kind.is_signal() && !self.select_reserved();
        if !on {
            self.unresolved = None;
            self.held = Logic::Unknown;
            self.candidate = None;
            self.sensing = Line::new();
            self.filtered = e.disabled_level;
            self.set_level(e.disabled_level, delta);
            return Ok(());
        }
        let read = if self.config.hysteresis {
            e.hysteresis.digitize_from(self.seen.value, self.held)
        } else {
            e.thresholds.digitize(self.seen.value)
        };
        let raw = if read.known().is_some() {
            self.unresolved = None;
            self.held = read;
            read
        } else {
            delta.unresolved |= self.unresolved != Some(self.seen.value);
            self.unresolved = Some(self.seen.value);
            match e.unresolved {
                UnresolvedPolicy::Unknown => Logic::Unknown,
                UnresolvedPolicy::Low => Logic::Low,
                UnresolvedPolicy::High => Logic::High,
                UnresolvedPolicy::Hold => self.held,
            }
        };
        if raw == self.filtered {
            self.candidate = None;
        } else if e.filter == 0 {
            self.pass_filter(now, now, raw, delays, delta)?;
        } else if self.candidate.is_none_or(|(_, level)| level != raw) {
            let at = now.after(e.filter)?;
            self.candidate = Some((at, raw));
            delta.wakes.push(at);
        }
        Ok(())
    }

    fn pass_filter(
        &mut self,
        now: SimTime,
        at: SimTime,
        level: Logic,
        delays: bool,
        delta: &mut PadDelta,
    ) -> Result<(), TimeOverflow> {
        let delay = if delays {
            self.def.electrical.input_delay
        } else {
            0
        };
        let at = at.after(delay)?;
        self.filtered = level;
        if at <= now {
            self.set_level(level, delta);
        } else {
            self.sensing.queue.push_back((at, level));
            delta.wakes.push(at);
        }
        Ok(())
    }

    fn set_level(&mut self, level: Logic, delta: &mut PadDelta) {
        delta.level |= level != self.level;
        self.level = level;
    }

    /// Applies everything whose delay has elapsed.
    pub fn wake(
        &mut self,
        now: SimTime,
        delays: bool,
        delta: &mut PadDelta,
    ) -> Result<(), TimeOverflow> {
        if let Some(drive) = self.driving.due(now) {
            delta.drive = drive != self.drive;
            self.drive = drive;
        }
        if let Some((at, level)) = self.candidate.filter(|(at, _)| *at <= now) {
            self.candidate = None;
            self.pass_filter(now, at, level, delays, delta)?;
        }
        if let Some(level) = self.sensing.due(now) {
            self.set_level(level, delta);
        }
        Ok(())
    }
}
