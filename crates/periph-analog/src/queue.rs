//! Request queue: eight stages, a backup stage, trigger and gate selection.
use crate::bits::{Lanes, bit, field, flag};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

const STAGES: usize = 8;
/// CHNR, RF, ENSI, EXTR, PDD, MDPD, MDPU, CDEN and CDSEL of QINR.
const ENTRY: u32 = 0x7EFF;
const VALID: u32 = 8;

/// One queue entry in the layout of QINR.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry(u32);

impl Entry {
    pub fn new(word: u32) -> Self {
        Entry(word & ENTRY)
    }
    pub fn channel(self) -> u8 {
        field(self.0, 0, 5) as u8
    }
    pub fn refill(self) -> bool {
        bit(self.0, 5)
    }
    pub fn source_event(self) -> bool {
        bit(self.0, 6)
    }
    pub fn needs_trigger(self) -> bool {
        bit(self.0, 7)
    }
    /// PDD or MDPD.
    pub fn pull_down(self) -> bool {
        field(self.0, 9, 2) != 0
    }
    pub fn pull_up(self) -> bool {
        bit(self.0, 11)
    }
    /// CDSEL while CDEN is set.
    pub fn diagnostics(self) -> Option<u32> {
        bit(self.0, 12).then(|| field(self.0, 13, 2))
    }
}

/// Edge selection of XTMODE.
pub fn edge_matches(mode: u32, before: bool, after: bool) -> bool {
    match mode {
        1 => before && !after,
        2 => !before && after,
        3 => before != after,
        _ => false,
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    ctrl: u32,
    mode: u32,
    stages: VecDeque<Entry>,
    backup: Option<Entry>,
    event: bool,
}

impl Queue {
    /// SRCRESREG, or `None` if the channel selects the result register.
    pub fn result_register(&self) -> Option<u8> {
        Some(field(self.ctrl, 0, 4) as u8).filter(|&r| r != 0)
    }
    /// TRSEL.
    pub fn trigger_source(&self) -> u32 {
        field(self.ctrl, 6, 2)
    }
    /// XTSEL.
    pub fn trigger_input(&self) -> u8 {
        field(self.ctrl, 8, 4) as u8
    }
    /// XTMODE.
    pub fn trigger_mode(&self) -> u32 {
        field(self.ctrl, 13, 2)
    }
    /// GTSEL.
    pub fn gate_input(&self) -> u8 {
        field(self.ctrl, 16, 4) as u8
    }
    pub fn control(&self, trigger: bool, gate: bool) -> u32 {
        self.ctrl | flag(trigger, 12) | flag(gate, 20)
    }
    pub fn write_control(&mut self, w: Lanes) {
        self.ctrl = w.merge(self.ctrl, 0xF);
        self.ctrl = w.merge_if(self.ctrl, 0x6FC0, 15);
        self.ctrl = w.merge_if(self.ctrl, 0xF_0000, 23);
    }
    pub fn mode(&self) -> u32 {
        self.mode
    }
    pub fn write_mode(&mut self, w: Lanes) {
        self.mode = w.merge(self.mode, 0x1_0007);
        if w.strobe(8) {
            if self.backup.take().is_none() {
                self.stages.pop_front();
            }
            self.event = false;
        }
        if w.strobe(10) {
            self.stages.clear();
            self.backup = None;
            self.event = false;
        }
        if w.strobe(11) {
            self.event = false;
        }
        if w.strobe(9) {
            self.event = true;
        }
    }
    /// A trigger from outside the queue, which ENTR enables.
    pub fn external_trigger(&mut self) {
        self.event |= bit(self.mode, 2);
    }
    /// FILL counts from the second entry. EMPTY tells an empty queue from one entry.
    pub fn status(&self, gate: bool) -> u32 {
        let fill = self.stages.len().saturating_sub(1) as u32;
        fill | flag(self.stages.is_empty(), 5) | flag(gate, 7) | flag(self.event, 8)
    }
    pub fn first(&self) -> u32 {
        self.stages.front().map_or(0, |e| e.0 | 1 << VALID)
    }
    pub fn backup(&self) -> u32 {
        self.backup.map_or(0, |e| e.0 | 1 << VALID)
    }
    /// An entry for a full queue is lost.
    pub fn push(&mut self, entry: Entry) {
        if self.stages.len() < STAGES {
            self.stages.push_back(entry);
        }
    }
    fn gate_open(&self, gate: bool) -> bool {
        match field(self.mode, 0, 2) {
            0 => false,
            1 => true,
            2 => gate,
            _ => !gate,
        }
    }
    /// The entry that requests a conversion now.
    pub fn request(&self, gate: bool) -> Option<Entry> {
        if !self.gate_open(gate) {
            return None;
        }
        self.backup.or_else(|| {
            let first = *self.stages.front()?;
            (!first.needs_trigger() || self.event).then_some(first)
        })
    }
    /// The requested conversion starts. An entry with RF goes to the end of the queue.
    pub fn take(&mut self) {
        if self.backup.take().is_some() {
            return;
        }
        let Some(entry) = self.stages.pop_front() else {
            return;
        };
        if entry.needs_trigger() {
            self.event = false;
        }
        if entry.refill() {
            self.push(entry);
        }
    }
    /// A started conversion was cancelled. It is repeated unless RPTDIS is set.
    pub fn cancelled(&mut self, entry: Entry) {
        if !bit(self.mode, 16) {
            self.backup = Some(entry);
        }
    }
    /// Requests the same entry again, for the next step of an external multiplexer.
    pub fn repeat(&mut self, entry: Entry) {
        self.backup = Some(entry);
    }
}
