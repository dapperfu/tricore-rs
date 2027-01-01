//! Registers and running work of one converter group.
use crate::{
    bits::{bit, field, flag},
    emux::Emux,
    queue::{Entry, Queue},
    results::ResultBank,
    timing::Countdown,
};
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;

pub const QUEUES: usize = 3;

/// A conversion in its sample phase while `code` is `None`, then in its conversion phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversion {
    pub source: u8,
    pub entry: Entry,
    /// Requested channel, which selects the settings.
    pub channel: u8,
    /// Channel at the multiplexer after ALIAS.
    pub input: u8,
    pub clock: Countdown,
    /// Length of the phase after sampling.
    pub convert: u64,
    pub code: Option<u16>,
    /// Started by the master of a synchronization group.
    pub follower: bool,
    pub emux: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Calibration {
    #[default]
    Idle,
    Pending,
    Running(Countdown),
}

/// Whether the analog part can convert.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Awake {
    #[default]
    No,
    Until(SimTime),
    Yes,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// Level at each input in microvolts, kept over resets.
    pub pins: [Option<i64>; 16],
    /// Levels of gate and trigger inputs A to P, kept over resets.
    pub gates: u16,
    pub triggers: u16,

    /// ANONC, and the mode in effect, which a synchronization master can set.
    pub requested_mode: u32,
    pub mode: u32,
    pub awake: Awake,
    pub calibration: Calibration,
    pub running: Option<Conversion>,
    /// CHNR and CSRC of the last conversion.
    pub last: (u8, u8),

    pub arbpr: u32,
    pub ancfg: u32,
    pub classes: [u32; 2],
    pub alias: u32,
    pub bound: u32,
    pub synctr: u32,
    pub chctr: [u32; 16],
    pub queues: [Queue; QUEUES],
    pub results: ResultBank,
    pub emux: Emux,
    pub channel_flags: u32,
    pub result_flags: u32,
    pub source_flags: u32,
    pub channel_nodes: [u32; 2],
    pub result_nodes: [u32; 2],
    pub source_nodes: u32,
}

impl Group {
    pub fn reset(&mut self) {
        *self = Group {
            pins: self.pins,
            gates: self.gates,
            triggers: self.triggers,
            alias: 0x100,
            ..Group::default()
        };
    }
    pub fn arbcfg(&self) -> u32 {
        let sampling = self.running.is_some_and(|c| c.code.is_none());
        let calibrating = self.calibration != Calibration::Idle;
        let (channel, source) = self.last;
        self.requested_mode
            | self.mode << 16
            | u32::from(source) << 18
            | u32::from(channel) << 20
            | flag(self.running.is_some_and(|c| c.follower), 25)
            | flag(calibrating, 28)
            | flag(self.running.is_some() || calibrating, 30)
            | flag(sampling, 31)
    }
    pub fn gate(&self, queue: usize) -> bool {
        bit(self.gates.into(), self.queues[queue].gate_input().into())
    }
    pub fn trigger_level(&self, queue: usize) -> bool {
        match self.queues[queue].trigger_input() {
            15 => self.gate(queue),
            n => bit(self.triggers.into(), n.into()),
        }
    }
    pub fn priority(&self, queue: usize) -> u32 {
        field(self.arbpr, 4 * queue as u32, 2)
    }
    /// Whether the slot of `queue` may cancel a conversion of lower priority.
    pub fn cancels(&self, queue: usize) -> bool {
        bit(self.arbpr, 4 * queue as u32 + 3)
    }
    pub fn slot_enabled(&self, queue: usize) -> bool {
        bit(self.arbpr, 24 + queue as u32)
    }
    pub fn channel_control(&self, channel: u8) -> u32 {
        self.chctr.get(usize::from(channel)).copied().unwrap_or(0)
    }
    /// The multiplexer setting for a requested channel. Channels 0 and 1 go through ALIAS.
    pub fn aliased(&self, channel: u8) -> u8 {
        match channel {
            0 | 1 => field(self.alias, 8 * u32::from(channel), 5) as u8,
            _ => channel,
        }
    }
    pub fn result_register(&self, queue: usize, channel: u8) -> u8 {
        self.queues[queue]
            .result_register()
            .unwrap_or(field(self.channel_control(channel), 16, 4) as u8)
    }
    /// Whether the result goes to the global result register.
    pub fn uses_global_result(&self, channel: u8) -> bool {
        bit(self.channel_control(channel), 20)
    }
}

/// The node pointer of event `n` in registers with eight pointers each.
pub fn node_pointer(registers: &[u32; 2], n: u32) -> u32 {
    field(registers[usize::from(n > 7)], 4 * (n % 8), 4)
}
