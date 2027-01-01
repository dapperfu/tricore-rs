//! What an observer sees, why a run stops, and where a debugger wants it to stop.
use sim_kernel::SimTime;
use sim_nets::NetState;
use sim_pads::PadEvent;
use std::collections::BTreeSet;
use std::ops::Range;

/// Sees what happens during a run. It cannot change the device.
pub trait Observer {
    fn pad_event(&mut self, _t: SimTime, _pad: &str, _event: &PadEvent) {}
    fn net_change(&mut self, _t: SimTime, _net: &str, _state: NetState) {}
    fn trap(&mut self, _t: SimTime, _core: usize, _pc: u32, _class: u8, _tin: u8) {}
    /// Called before an instruction, if `wants_instructions` is true at the start of the run.
    fn instruction(&mut self, _t: SimTime, _core: usize, _pc: u32) {}
    fn wants_instructions(&self) -> bool {
        false
    }
    fn reset(&mut self, _t: SimTime, _reason: &str) {}
    /// Asked after each delivered event.
    fn stop_requested(&mut self) -> bool {
        false
    }
}

/// An observer that sees nothing.
pub struct Silent;
impl Observer for Silent {}

/// Why a run returned.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// The time limit is reached.
    Limit,
    /// The observer asked for it.
    Requested,
    /// The instruction at `pc` has not run yet.
    Breakpoint { core: usize, pc: u32 },
    /// The access has happened. `pc` is the instruction that made it.
    Watchpoint {
        core: usize,
        pc: u32,
        address: u32,
        write: bool,
    },
    /// A DEBUG instruction with debug mode enabled.
    Debug { core: usize, pc: u32 },
    /// The single step is done.
    Stepped,
    /// No core runs and no event is queued: nothing can ever happen again.
    Idle,
    /// Something without a model. `core` is the CPU that caused it, if one did.
    Unsupported {
        core: Option<usize>,
        pc: u32,
        what: String,
    },
}

/// Non-cached address of a cached one. Other addresses stay.
pub(crate) const fn uncached(address: u32) -> u32 {
    match address >> 28 {
        8 | 9 => address | 0x2000_0000,
        _ => address,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Watch {
    pub range: Range<u32>,
    pub read: bool,
    pub write: bool,
}

/// Stops for a debugger. They hold for all cores and survive a reset.
///
/// Cached and non-cached addresses are the same. An address in a local view, 0xC or 0xD, matches
/// every core in its own memory. A global address matches through every view.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Breakpoints {
    code: BTreeSet<u32>,
    pub(crate) watches: Vec<Watch>,
}

impl Breakpoints {
    /// Returns false if the breakpoint existed.
    pub fn add(&mut self, address: u32) -> bool {
        self.code.insert(uncached(address))
    }
    /// Returns false if there was none.
    pub fn remove(&mut self, address: u32) -> bool {
        self.code.remove(&uncached(address))
    }
    pub fn add_watch(&mut self, address: u32, len: u32, read: bool, write: bool) {
        let start = uncached(address);
        self.watches.push(Watch {
            range: start..start.saturating_add(len),
            read,
            write,
        });
    }
    /// Removes a watchpoint that was added with the same values.
    pub fn remove_watch(&mut self, address: u32, len: u32, read: bool, write: bool) -> bool {
        let start = uncached(address);
        let gone = Watch {
            range: start..start.saturating_add(len),
            read,
            write,
        };
        let found = self.watches.iter().position(|w| *w == gone);
        found.map(|n| self.watches.swap_remove(n)).is_some()
    }
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    pub fn is_empty(&self) -> bool {
        self.code.is_empty() && self.watches.is_empty()
    }
    pub(crate) fn has_code(&self) -> bool {
        !self.code.is_empty()
    }
    /// `pc` as the core sees it, `global` on the bus.
    pub(crate) fn hit(&self, pc: u32, global: u32) -> bool {
        self.code.contains(&uncached(pc)) || self.code.contains(&global)
    }
}
