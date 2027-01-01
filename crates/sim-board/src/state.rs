//! The mutable part of a board, next to the device.

use crate::action::Action;
use crate::parts::{AnyPart, digital};
use crate::wave::Trace;
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_mcu::Observer;
use sim_nets::{Drive, EndpointId, FaultId, LinkId, NetState};
use sim_pads::{PadConfig, PadEvent};
use std::collections::BTreeMap;

/// A pin of a part on a net.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Pin {
    pub number: usize,
    pub endpoint: EndpointId,
    pub driven: Drive,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Slot {
    pub name: String,
    pub part: AnyPart,
    pub pins: Vec<Pin>,
}

impl Slot {
    /// Outputs that differ from what the nets have.
    pub fn changed(&self) -> impl Iterator<Item = (EndpointId, Drive)> + '_ {
        let pins = self.pins.iter();
        pins.filter_map(|p| {
            let wanted = self.part.get().output(p.number);
            (wanted != p.driven).then_some((p.endpoint, wanted))
        })
    }
    pub fn applied(&mut self) {
        for p in &mut self.pins {
            p.driven = self.part.get().output(p.number);
        }
    }
}

/// A net that the recording or a part listens to.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Tap {
    pub seen: NetState,
    pub wave: Option<usize>,
    /// Slot and pin number.
    pub pins: Vec<(usize, usize)>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    pub slots: Vec<Slot>,
    /// By the name of the net.
    pub taps: BTreeMap<String, Tap>,
    /// Buttons, resistors and stimuli, by the name of their endpoint.
    pub sources: BTreeMap<String, EndpointId>,
    pub wires: BTreeMap<String, LinkId>,
    /// By pad.
    pub faults: BTreeMap<String, Vec<FaultId>>,
    /// The configuration of each pad right after the last reset from outside.
    pub after_reset: BTreeMap<String, PadConfig>,
    pub trace: Trace,
    /// In time order.
    pub schedule: Vec<(SimTime, Action)>,
}

impl State {
    pub fn next_event(&self) -> Option<SimTime> {
        let parts = self.slots.iter().filter_map(|s| s.part.get().next_event());
        parts.chain(self.schedule.first().map(|s| s.0)).min()
    }

    /// Shows a settled net to the recording and to the parts on it.
    pub fn net_changed(&mut self, now: SimTime, net: &str, state: NetState) {
        let Some(tap) = self.taps.get_mut(net) else {
            return;
        };
        tap.seen = state;
        if let Some(wave) = tap.wave {
            self.trace.record(wave, now, state.into());
        }
        for (slot, pin) in &tap.pins {
            if let Some(slot) = self.slots.get_mut(*slot) {
                let part = slot.part.get_mut();
                part.input(now, *pin, digital(state));
                part.advance(now);
            }
        }
    }
}

/// Passes events of the device to the board and to the observer of the user, and ends the run
/// when a part has to answer before `until`.
pub(crate) struct Listener<'a> {
    pub state: &'a mut State,
    pub user: &'a mut dyn Observer,
    pub until: SimTime,
    /// A net with a tap changed since the last question.
    pub touched: bool,
    pub answer: bool,
    pub user_stop: bool,
}

impl Observer for Listener<'_> {
    fn pad_event(&mut self, t: SimTime, pad: &str, event: &PadEvent) {
        self.user.pad_event(t, pad, event);
    }
    fn net_change(&mut self, t: SimTime, net: &str, state: NetState) {
        if self.state.taps.contains_key(net) {
            self.state.net_changed(t, net, state);
            self.touched = true;
        }
        self.user.net_change(t, net, state);
    }
    fn trap(&mut self, t: SimTime, core: usize, pc: u32, class: u8, tin: u8) {
        self.user.trap(t, core, pc, class, tin);
    }
    fn instruction(&mut self, t: SimTime, core: usize, pc: u32) {
        self.user.instruction(t, core, pc);
    }
    fn wants_instructions(&self) -> bool {
        self.user.wants_instructions()
    }
    fn reset(&mut self, t: SimTime, reason: &str) {
        self.user.reset(t, reason);
    }
    fn stop_requested(&mut self) -> bool {
        if std::mem::take(&mut self.touched) {
            self.answer |= self
                .state
                .slots
                .iter()
                .any(|s| s.changed().next().is_some())
                || self.state.next_event().is_some_and(|at| at < self.until);
        }
        self.user_stop |= self.user.stop_requested();
        self.answer || self.user_stop
    }
}
