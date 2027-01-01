use crate::config::{
    DriveReason, InputDef, InputId, InputLevel, InputSelect, InputSource, Lvds, PadConfig, PadDef,
    PadElectrical, PadId, PadKind, SignalId,
};
use crate::pad::{Pad, PadDelta};
use serde::{Deserialize, Serialize};
use sim_kernel::{SimTime, TimeOverflow};
use sim_nets::{Drive, Level, Logic, NetError, NetState, NetValue, Rails};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Selector {
    Pad(PadId),
    Input(InputId),
}

/// A consequence of a call on a [`PadBank`], in causal order.
///
/// Reference: e200-rs requirements PAD-021, PAD-030
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PadEvent {
    /// The pad's contribution to its net changed. The caller applies it and answers with
    /// [`PadBank::net_changed`], even when the net state stays the same, so that the input side
    /// only ever sees the settled net. [`crate::Fabric`] does this.
    Drive { pad: PadId, drive: Drive },
    /// The input buffer output changed: the GPIO input data of the pad.
    Level { pad: PadId, level: Logic },
    /// A peripheral input changed behind the input multiplexer.
    Input { input: InputId, level: Logic },
    /// The voltage behind the analog switch changed. `None` means off or undefined.
    Analog { pad: PadId, microvolts: Option<i64> },
    /// The enabled input buffer sees no defined level.
    Unresolved { pad: PadId, value: NetValue },
    /// Software selected a source that the device does not have.
    ReservedSelect { selector: Selector, select: u8 },
    /// Call `wake` for this pad at `at`, in `Phase::Net`, after stimuli of the same instant.
    Wake { pad: PadId, at: SimTime },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PadError {
    DuplicateName(String),
    UnknownPad(PadId),
    UnknownInput(InputId),
    UnknownBank,
    /// Nothing outside the device may drive this pad.
    NotDrivable {
        pad: String,
        kind: PadKind,
    },
    /// The pad already belongs to a differential pair, or would be its own partner.
    AlreadyPaired(String),
    Net(NetError),
    Time(TimeOverflow),
    Full,
}

impl fmt::Display for PadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateName(n) => write!(f, "pad or input name {n:?} is already used"),
            Self::UnknownPad(p) => write!(f, "no pad with handle {}", p.0),
            Self::UnknownInput(i) => write!(f, "no peripheral input with handle {}", i.0),
            Self::UnknownBank => f.write_str("no such pad bank"),
            Self::NotDrivable { pad, kind } => {
                write!(f, "pad {pad} is {kind:?} and cannot be driven from outside")
            }
            Self::AlreadyPaired(n) => write!(f, "pad {n} cannot join another pair"),
            Self::Net(e) => e.fmt(f),
            Self::Time(e) => e.fmt(f),
            Self::Full => f.write_str("too many pads or inputs for 32-bit handles"),
        }
    }
}
impl std::error::Error for PadError {}
impl From<NetError> for PadError {
    fn from(e: NetError) -> Self {
        Self::Net(e)
    }
}
impl From<TimeOverflow> for PadError {
    fn from(e: TimeOverflow) -> Self {
        Self::Time(e)
    }
}

/// Configuration, drive and observed state of a pad, kept apart for diagnosis.
///
/// Reference: e200-rs requirements PAD-022, PAD-023
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PadStatus {
    pub name: String,
    pub kind: PadKind,
    pub domain: String,
    pub rails: Rails,
    pub config: PadConfig,
    /// The selected input level class, if the pad has it at this supply.
    pub input_level: Option<InputLevel>,
    /// The other pad of a differential pair.
    pub partner: Option<PadId>,
    /// The signal behind the output multiplexer, if the select value has one.
    pub source: Option<SignalId>,
    pub source_drive: Drive,
    /// What the pad contributes at the pin, after the output delay.
    pub drive: Drive,
    /// The resolved state at the pin.
    pub net: NetState,
    pub level: Logic,
    /// The value that the enabled input buffer cannot turn into a level.
    pub unresolved: Option<NetValue>,
    pub analog: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Input {
    def: InputDef,
    config: InputSelect,
    level: Logic,
}

/// The pads and multiplexers of one device.
///
/// Reference: e200-rs requirements PAD-001, PAD-002, PAD-005, PAD-006, PAD-007
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PadBank {
    pads: Vec<Pad>,
    inputs: Vec<Input>,
    signals: BTreeMap<SignalId, Drive>,
    names: BTreeMap<String, PadId>,
    input_names: BTreeMap<String, InputId>,
    /// Pads and inputs that can select each signal or pad.
    signal_pads: BTreeMap<SignalId, BTreeSet<PadId>>,
    signal_inputs: BTreeMap<SignalId, BTreeSet<InputId>>,
    pad_inputs: BTreeMap<PadId, BTreeSet<InputId>>,
    /// Both directions of each differential pair.
    partners: BTreeMap<PadId, PadId>,
    safe_mode: bool,
    delays: bool,
}

impl PadBank {
    /// `delays` applies the propagation delays, for the instruction-timed mode and above.
    /// Glitch filters always apply.
    ///
    /// Reference: e200-rs requirements PAD-026
    pub fn new(delays: bool) -> Self {
        PadBank {
            pads: Vec::new(),
            inputs: Vec::new(),
            signals: BTreeMap::new(),
            names: BTreeMap::new(),
            input_names: BTreeMap::new(),
            signal_pads: BTreeMap::new(),
            signal_inputs: BTreeMap::new(),
            pad_inputs: BTreeMap::new(),
            partners: BTreeMap::new(),
            safe_mode: false,
            delays,
        }
    }

    /// Adds a pad in its reset configuration. [`PadBank::reset`] makes it drive.
    pub fn add_pad(&mut self, def: PadDef) -> Result<PadId, PadError> {
        let id = PadId(u32::try_from(self.pads.len()).map_err(|_| PadError::Full)?);
        if self.names.contains_key(&def.name) {
            return Err(PadError::DuplicateName(def.name));
        }
        self.names.insert(def.name.clone(), id);
        for s in def.sources.values() {
            self.signal_pads.entry(s.signal).or_default().insert(id);
        }
        self.pads.push(Pad::new(def));
        Ok(id)
    }

    /// The other pad of a differential pair.
    pub fn partner(&self, pad: PadId) -> Option<PadId> {
        self.partners.get(&pad).copied()
    }

    /// Makes two pads a differential pair. It matters while they are configured for [`Lvds`].
    pub fn add_pair(&mut self, a: PadId, b: PadId) -> Result<(), PadError> {
        for id in [a, b] {
            let name = &self.pad(id)?.def.name;
            if a == b || self.partners.contains_key(&id) {
                return Err(PadError::AlreadyPaired(name.clone()));
            }
        }
        self.partners.insert(a, b);
        self.partners.insert(b, a);
        Ok(())
    }

    pub fn add_input(&mut self, def: InputDef) -> Result<InputId, PadError> {
        let id = InputId(u32::try_from(self.inputs.len()).map_err(|_| PadError::Full)?);
        if self.input_names.contains_key(&def.name) {
            return Err(PadError::DuplicateName(def.name));
        }
        for s in def.sources.values() {
            if let InputSource::Pad(p) = s {
                self.pad(*p)?;
            }
        }
        for s in def.sources.values() {
            match s {
                InputSource::Pad(p) => self.pad_inputs.entry(*p).or_default().insert(id),
                InputSource::Signal(s) => self.signal_inputs.entry(*s).or_default().insert(id),
                InputSource::Constant(_) => continue,
            };
        }
        self.input_names.insert(def.name.clone(), id);
        self.inputs.push(Input {
            config: def.reset,
            def,
            level: Logic::Unknown,
        });
        let level = self.routed(id);
        self.inputs[id.index()].level = level;
        Ok(id)
    }

    pub fn pads(&self) -> impl Iterator<Item = PadId> + use<> {
        (0..self.pads.len() as u32).map(PadId)
    }
    pub fn pad_id(&self, name: &str) -> Option<PadId> {
        self.names.get(name).copied()
    }
    pub fn input_id(&self, name: &str) -> Option<InputId> {
        self.input_names.get(name).copied()
    }
    pub fn def(&self, pad: PadId) -> Option<&PadDef> {
        self.pads.get(pad.index()).map(|p| &p.def)
    }
    pub fn input_def(&self, input: InputId) -> Option<&InputDef> {
        self.inputs.get(input.index()).map(|i| &i.def)
    }
    /// GPIO input data of a pad.
    pub fn level(&self, pad: PadId) -> Option<Logic> {
        self.pads.get(pad.index()).map(|p| p.level)
    }
    pub fn input_level(&self, input: InputId) -> Option<Logic> {
        self.inputs.get(input.index()).map(|i| i.level)
    }
    pub fn input_select(&self, input: InputId) -> Option<InputSelect> {
        self.inputs.get(input.index()).map(|i| i.config)
    }
    pub fn status(&self, pad: PadId) -> Option<PadStatus> {
        let p = self.pads.get(pad.index())?;
        Some(PadStatus {
            name: p.def.name.clone(),
            kind: p.def.kind,
            domain: p.def.domain.clone(),
            rails: p.def.electrical.rails,
            config: p.config,
            input_level: p.def.electrical.levels.get(&p.config.input_level).copied(),
            partner: self.partner(pad),
            source: p.def.sources.get(&p.config.select).map(|s| s.signal),
            source_drive: self.source_drive(p),
            drive: p.drive,
            net: p.seen,
            level: p.level,
            unresolved: p.unresolved,
            analog: p.analog,
        })
    }

    /// Purpose: Reject external drives that the pad's kind forbids.
    /// Reference: e200-rs requirements PAD-031
    pub fn check_external_drive(&self, pad: PadId, reason: DriveReason) -> Result<(), PadError> {
        let def = &self.pad(pad)?.def;
        let fault = reason == DriveReason::Fault && def.fault_drive;
        if def.kind.accepts_stimulus() || fault {
            return Ok(());
        }
        Err(PadError::NotDrivable {
            pad: def.name.clone(),
            kind: def.kind,
        })
    }

    /// Returns pads and multiplexers to their reset configuration and drops delayed changes.
    /// Peripheral signals keep their value until the peripherals, reset on their own, change it.
    ///
    /// Reference: e200-rs requirements PAD-005, TIME-012
    pub fn reset(&mut self, now: SimTime) -> Result<Vec<PadEvent>, PadError> {
        let mut out = Vec::new();
        self.safe_mode = false;
        for p in &mut self.pads {
            p.reset();
        }
        for i in &mut self.inputs {
            i.config = i.def.reset;
        }
        for id in self.pads() {
            self.refresh(now, id, &mut out)?;
        }
        for i in 0..self.inputs.len() as u32 {
            self.route(InputId(i), &mut out);
        }
        Ok(out)
    }

    pub fn configure(
        &mut self,
        now: SimTime,
        pad: PadId,
        config: PadConfig,
    ) -> Result<Vec<PadEvent>, PadError> {
        self.pad(pad)?;
        let mut out = Vec::new();
        let p = &mut self.pads[pad.index()];
        let reselected = p.config.select != config.select;
        p.config = config;
        if reselected && p.select_reserved() {
            out.push(PadEvent::ReservedSelect {
                selector: Selector::Pad(pad),
                select: config.select,
            });
        }
        self.refresh(now, pad, &mut out)?;
        Ok(out)
    }

    /// Replaces the electrical properties of a pad, for example after its supply changed.
    pub fn set_electrical(
        &mut self,
        now: SimTime,
        pad: PadId,
        electrical: PadElectrical,
    ) -> Result<Vec<PadEvent>, PadError> {
        self.pad(pad)?;
        let mut out = Vec::new();
        self.pads[pad.index()].def.electrical = electrical;
        self.refresh(now, pad, &mut out)?;
        Ok(out)
    }

    /// Selects the source of a peripheral input. A reserved select reads Unknown.
    pub fn select_input(
        &mut self,
        input: InputId,
        config: InputSelect,
    ) -> Result<Vec<PadEvent>, PadError> {
        let i = self
            .inputs
            .get_mut(input.index())
            .ok_or(PadError::UnknownInput(input))?;
        let mut out = Vec::new();
        let reselected = i.config.select != config.select;
        i.config = config;
        if reselected && !i.def.sources.contains_key(&config.select) {
            out.push(PadEvent::ReservedSelect {
                selector: Selector::Input(input),
                select: config.select,
            });
        }
        self.route(input, &mut out);
        Ok(out)
    }

    /// Sets the drive of a peripheral or GPIO output signal.
    pub fn set_signal(
        &mut self,
        now: SimTime,
        signal: SignalId,
        drive: Drive,
    ) -> Result<Vec<PadEvent>, PadError> {
        let mut out = Vec::new();
        if self.signals.insert(signal, drive) == Some(drive) {
            return Ok(out);
        }
        /*
         * Purpose: Update only the pads and inputs that select the signal.
         * Requirements: None
         * Plans: 34@plans/20270101_161436_faster-pins-and-wires.md
         */
        let pads = self.signal_pads.get(&signal).into_iter().flatten().copied();
        let on = |p: &PadId| self.pads[p.index()].source() == Some(signal);
        debug_assert!(
            pads.clone()
                .filter(|p| !on(p))
                .all(|p| self.settled(now, p))
        );
        let pads: Vec<PadId> = pads.filter(on).collect();
        for pad in pads {
            self.refresh(now, pad, &mut out)?;
        }
        let inputs = self.signal_inputs.get(&signal).into_iter().flatten();
        let on = |id: &&InputId| {
            let i = &self.inputs[id.index()];
            i.def.sources.get(&i.config.select) == Some(&InputSource::Signal(signal))
        };
        let inputs: Vec<InputId> = inputs.filter(on).copied().collect();
        for input in inputs {
            self.route(input, &mut out);
        }
        Ok(out)
    }

    /// Whether an update of the pad would change nothing.
    fn settled(&self, now: SimTime, id: PadId) -> bool {
        let mut pad = self.pads[id.index()].clone();
        let signal = self.source_drive(&pad);
        let other = self.partners.get(&id).map(|p| self.pads[p.index()].seen);
        let mut delta = PadDelta::default();
        let done = pad
            .update_output(now, signal, self.safe_mode, self.delays, &mut delta)
            .and_then(|()| pad.update_input(now, other, self.delays, &mut delta));
        done.is_ok() && delta == PadDelta::default()
    }

    /// Turns off the drivers of all pads without `safe_mode_output`, or restores them.
    pub fn set_safe_mode(&mut self, now: SimTime, on: bool) -> Result<Vec<PadEvent>, PadError> {
        let mut out = Vec::new();
        self.safe_mode = on;
        for pad in self.pads() {
            self.refresh(now, pad, &mut out)?;
        }
        Ok(out)
    }

    /// Tells a pad the resolved state at its pin.
    pub fn net_changed(
        &mut self,
        now: SimTime,
        pad: PadId,
        state: NetState,
    ) -> Result<Vec<PadEvent>, PadError> {
        let mut out = Vec::new();
        self.show(now, pad, state, &mut out)?;
        Ok(out)
    }

    /// Like [`PadBank::net_changed`], into a list of the caller.
    pub(crate) fn show(
        &mut self,
        now: SimTime,
        pad: PadId,
        state: NetState,
        out: &mut Vec<PadEvent>,
    ) -> Result<(), PadError> {
        self.pad(pad)?;
        self.pads[pad.index()].seen = state;
        let partner = self.partners.get(&pad).copied().filter(|p| {
            let lvds = self.pads[p.index()].config.lvds;
            matches!(lvds, Lvds::Receive { .. })
        });
        for id in std::iter::once(pad).chain(partner) {
            let mut delta = PadDelta::default();
            self.update_input(now, id, &mut delta)?;
            self.publish(id, delta, out);
        }
        Ok(())
    }

    /// Continues a delayed change after [`PadEvent::Wake`].
    pub fn wake(&mut self, now: SimTime, pad: PadId) -> Result<Vec<PadEvent>, PadError> {
        self.pad(pad)?;
        let mut out = Vec::new();
        let mut delta = PadDelta::default();
        self.pads[pad.index()].wake(now, self.delays, &mut delta)?;
        self.publish(pad, delta, &mut out);
        Ok(out)
    }

    fn pad(&self, id: PadId) -> Result<&Pad, PadError> {
        self.pads.get(id.index()).ok_or(PadError::UnknownPad(id))
    }

    fn update_input(
        &mut self,
        now: SimTime,
        id: PadId,
        delta: &mut PadDelta,
    ) -> Result<(), TimeOverflow> {
        let other = self.partners.get(&id).map(|p| self.pads[p.index()].seen);
        self.pads[id.index()].update_input(now, other, self.delays, delta)
    }

    fn source_drive(&self, pad: &Pad) -> Drive {
        pad.source()
            .and_then(|s| self.signals.get(&s))
            .copied()
            .unwrap_or_default()
    }

    fn refresh(
        &mut self,
        now: SimTime,
        id: PadId,
        out: &mut Vec<PadEvent>,
    ) -> Result<(), PadError> {
        let signal = self.source_drive(self.pad(id)?);
        let mut delta = PadDelta::default();
        let p = &mut self.pads[id.index()];
        p.update_output(now, signal, self.safe_mode, self.delays, &mut delta)?;
        if !delta.drive {
            self.update_input(now, id, &mut delta)?;
        }
        self.publish(id, delta, out);
        Ok(())
    }

    fn publish(&mut self, pad: PadId, delta: PadDelta, out: &mut Vec<PadEvent>) {
        let p = &self.pads[pad.index()];
        if delta.drive {
            out.push(PadEvent::Drive {
                pad,
                drive: p.drive,
            });
        }
        if let (true, Some(value)) = (delta.unresolved, p.unresolved) {
            out.push(PadEvent::Unresolved { pad, value });
        }
        if delta.analog {
            out.push(PadEvent::Analog {
                pad,
                microvolts: p.analog,
            });
        }
        out.extend(delta.wakes.iter().map(|at| PadEvent::Wake { pad, at: *at }));
        if delta.level {
            out.push(PadEvent::Level {
                pad,
                level: p.level,
            });
            // All of them: during a reset, an input can have a new selection and the old level.
            let inputs = self.pad_inputs.get(&pad).into_iter().flatten().copied();
            for input in inputs.collect::<Vec<_>>() {
                self.route(input, out);
            }
        }
    }

    /// The level that the input multiplexer passes. Inside the chip, a signal that is not
    /// driven to a digital level reads Unknown.
    fn routed(&self, input: InputId) -> Logic {
        let i = &self.inputs[input.index()];
        let level = match i.def.sources.get(&i.config.select) {
            Some(InputSource::Pad(p)) => self.pads[p.index()].level,
            Some(InputSource::Constant(high)) => Logic::from_bool(*high),
            Some(InputSource::Signal(s)) => match self.signals.get(s) {
                Some(Drive::Active {
                    level: Level::Low, ..
                }) => Logic::Low,
                Some(Drive::Active {
                    level: Level::High, ..
                }) => Logic::High,
                _ => Logic::Unknown,
            },
            None => Logic::Unknown,
        };
        match level.known() {
            Some(high) => Logic::from_bool(high != i.config.invert),
            None => level,
        }
    }

    fn route(&mut self, input: InputId, out: &mut Vec<PadEvent>) {
        let level = self.routed(input);
        let was = std::mem::replace(&mut self.inputs[input.index()].level, level);
        if was != level {
            out.push(PadEvent::Input { input, level });
        }
    }
}
