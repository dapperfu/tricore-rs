//! Saving and restoring the complete state.
use crate::Mcu;
use crate::cpu::CpuTime;
use crate::system::{Event, Protection};
use crate::wiring::ModuleId;
use serde::{Deserialize, Serialize};
use sim_kernel::{EventKey, Rate, Scheduler, SimTime};
use sim_pads::Fabric;
use sim_periph::{Clock, Effect, ResetKind, Token};
use std::borrow::Cow;
use std::collections::{BTreeMap, VecDeque};
use tricore_memory::Memory;

/// Changes with every change of the format.
const VERSION: u32 = 1;

/// The parts are borrowed when a state is saved, and owned when it is restored.
#[derive(Serialize, Deserialize)]
struct State<'a> {
    version: u32,
    device: Cow<'a, str>,
    now: SimTime,
    memories: Cow<'a, [Memory]>,
    modules: Vec<Vec<u8>>,
    cores: Vec<Vec<u8>>,
    cpus: Cow<'a, [CpuTime]>,
    fabric: Cow<'a, Fabric>,
    scheduler: Cow<'a, Scheduler<Event>>,
    tokens: Cow<'a, BTreeMap<(ModuleId, Token), EventKey>>,
    queue: Cow<'a, VecDeque<(ModuleId, Effect)>>,
    clocks: Cow<'a, BTreeMap<Clock, Option<Rate>>>,
    protection: Cow<'a, Protection>,
    reset: Option<(ResetKind, String)>,
    held: bool,
    unsupported: Cow<'a, BTreeMap<String, u64>>,
    passed: Option<(usize, u32)>,
}

impl Mcu {
    /// The complete state of device and nets. Breakpoints belong to the debugger and stay out.
    pub fn save(&self) -> Result<Vec<u8>, String> {
        let s = &self.system;
        let cores = self.cores.iter().map(|c| c.save());
        let state = State {
            version: VERSION,
            device: self.device.name().into(),
            now: s.now,
            memories: s.map.memories.as_slice().into(),
            modules: s.modules.iter().map(|m| m.model.get().save()).collect(),
            cores: cores.collect::<Result<_, _>>().map_err(|e| e.to_string())?,
            cpus: s.cpus.as_slice().into(),
            fabric: Cow::Borrowed(&s.fabric),
            scheduler: Cow::Borrowed(&s.scheduler),
            tokens: Cow::Borrowed(&s.tokens),
            queue: Cow::Borrowed(&s.queue),
            clocks: Cow::Borrowed(&s.clocks),
            protection: Cow::Borrowed(&s.protection),
            reset: s.reset.clone(),
            held: s.held,
            unsupported: Cow::Borrowed(&s.unsupported),
            passed: self.passed,
        };
        postcard::to_stdvec(&state).map_err(|e| e.to_string())
    }

    /// Restores a state of a device with the same definition and options. After an error the
    /// device needs another `restore` or a new start.
    pub fn restore(&mut self, state: &[u8]) -> Result<(), String> {
        let state: State = postcard::from_bytes(state).map_err(|e| e.to_string())?;
        if state.version != VERSION || state.device != self.device.name() {
            return Err(format!(
                "the state has version {} and belongs to {}, not version {VERSION} of {}",
                state.version,
                state.device,
                self.device.name()
            ));
        }
        let s = &mut self.system;
        let layout = |m: &[Memory]| m.iter().map(|m| (m.base(), m.size())).collect::<Vec<_>>();
        let fits = layout(&state.memories) == layout(&s.map.memories)
            && state.modules.len() == s.modules.len()
            && state.cores.len() == self.cores.len()
            && state.cpus.len() == s.cpus.len();
        if !fits {
            return Err("the state has other memories, modules or CPUs".into());
        }
        for (module, saved) in s.modules.iter_mut().zip(&state.modules) {
            let loaded = module.model.get_mut().load(saved);
            loaded.map_err(|e| format!("{}: {e}", module.name))?;
        }
        for (core, saved) in self.cores.iter_mut().zip(&state.cores) {
            core.load(saved).map_err(|e| e.to_string())?;
        }
        s.now = state.now;
        s.map.memories = state.memories.into_owned();
        s.cpus = state.cpus.into_owned();
        s.fabric = state.fabric.into_owned();
        s.scheduler = state.scheduler.into_owned();
        s.tokens = state.tokens.into_owned();
        s.queue = state.queue.into_owned();
        s.clocks = state.clocks.into_owned();
        s.protection = state.protection.into_owned();
        s.reset = state.reset;
        s.held = state.held;
        s.unsupported = state.unsupported.into_owned();
        s.notices.clear();
        s.failure = None;
        s.update_flash_state();
        self.passed = state.passed;
        Ok(())
    }
}
