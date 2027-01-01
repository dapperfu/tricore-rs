//! A device with a program, and everything an observer saw.
#![allow(dead_code)]
use sim_kernel::SimTime;
use sim_mcu::{Boot, Mcu, McuOptions, Observer, Stop};
use sim_nets::{Logic, NetState};
use sim_periph::ResetKind;
use std::collections::BTreeMap;
use tricore_debug::Firmware;

pub const US: u64 = 1_000_000;
pub const MS: u64 = 1_000 * US;

pub fn at(ps: u64) -> SimTime {
    SimTime::from_ps(ps)
}

/// The levels of all nets that changed, and the traps.
#[derive(Default, Debug, PartialEq, Eq, Clone)]
pub struct Trace {
    pub nets: BTreeMap<String, Vec<(SimTime, Logic)>>,
    pub traps: Vec<(usize, u8, u8)>,
    pub resets: Vec<(SimTime, String)>,
    /// A change of one of these nets stops the run.
    pub stop_at: Vec<&'static str>,
    stop: bool,
}

impl Observer for Trace {
    fn net_change(&mut self, t: SimTime, net: &str, state: NetState) {
        if let Some(level) = state.digital() {
            self.nets.entry(net.into()).or_default().push((t, level));
            self.stop |= self.stop_at.contains(&net);
        }
    }
    fn trap(&mut self, _: SimTime, core: usize, _: u32, class: u8, tin: u8) {
        self.traps.push((core, class, tin));
    }
    fn reset(&mut self, t: SimTime, reason: &str) {
        self.resets.push((t, reason.into()));
    }
    fn stop_requested(&mut self) -> bool {
        std::mem::take(&mut self.stop)
    }
}

pub struct Rig {
    pub mcu: Mcu,
    pub fw: Firmware,
    pub trace: Trace,
}

pub fn device(name: &str) -> &'static sim_definition::Device {
    sim_definition::device(name).expect("a device of the definitions")
}

pub fn load(mcu: &mut Mcu, fw: &Firmware) {
    for block in fw.image.blocks() {
        mcu.load(block.address, &block.data).expect("memory");
    }
}

/// A program of `tests/programs`, linked like the test firmware.
pub fn link(object: &[u8]) -> Vec<u8> {
    tricore_firmware::link(object, &tricore_firmware::TC37X).expect("a complete object")
}

impl Rig {
    pub fn new(elf: &[u8]) -> Self {
        Self::with(elf, McuOptions::default())
    }
    /// With these options, except that CPU0 starts at the entry of the program.
    pub fn with(elf: &[u8], options: McuOptions) -> Self {
        Self::on("TC37x", elf, options)
    }
    pub fn on(name: &str, elf: &[u8], options: McuOptions) -> Self {
        let fw = Firmware::parse(elf).expect("a test program");
        let boot = Boot::Entry(fw.image.entry.expect("an entry"));
        let options = McuOptions { boot, ..options };
        let mut mcu = Mcu::new(device(name), options).expect("a device");
        load(&mut mcu, &fw);
        mcu.reset(ResetKind::PowerOn).expect("a start address");
        let trace = Trace::default();
        Rig { mcu, fw, trace }
    }

    /// Runs to a time and insists that nothing else ends the run.
    pub fn run_to(&mut self, ps: u64) {
        let stop = self.mcu.run_until(at(ps), &mut self.trace);
        assert!(
            matches!(stop, Stop::Limit | Stop::Idle),
            "{stop:X?} at {} with traps {:?}",
            self.mcu.now(),
            self.trace.traps
        );
        assert_eq!(self.mcu.now(), at(ps));
    }

    pub fn address(&self, symbol: &str) -> u32 {
        let symbol = self.fw.symbols.by_name(symbol);
        symbol.expect("a symbol of the program").address
    }
    pub fn word_at(&self, core: usize, address: u32) -> u32 {
        let mut word = [0; 4];
        assert!(self.mcu.peek(core, address, &mut word), "0x{address:08X}");
        u32::from_le_bytes(word)
    }
    pub fn word(&self, symbol: &str) -> u32 {
        self.word_at(0, self.address(symbol))
    }
    /// What the pin shows outside.
    pub fn high(&self, pad: &str) -> bool {
        let pad = self.mcu.pad(pad).expect("a pad");
        match pad.net.digital() {
            Some(Logic::High) => true,
            Some(Logic::Low) => false,
            other => panic!("{pad:?} is {other:?}"),
        }
    }
    /// The times in picoseconds and levels of a pad.
    pub fn edges(&self, pad: &str) -> Vec<(u64, bool)> {
        let all = self.trace.nets.get(pad).map_or(&[][..], Vec::as_slice);
        let known = all.iter().filter_map(|(t, level)| match level {
            Logic::High => Some((t.as_ps(), true)),
            Logic::Low => Some((t.as_ps(), false)),
            _ => None,
        });
        let mut edges: Vec<(u64, bool)> = Vec::new();
        for (t, level) in known {
            if edges.last().is_none_or(|last| last.1 != level) {
                edges.push((t, level));
            }
        }
        edges
    }
    pub fn no_trap(&self) {
        assert_eq!(self.word("trap_class"), u32::MAX, "{:?}", self.trace.traps);
        assert_eq!(self.trace.traps, []);
    }
}

pub fn near(value: u64, expected: u64, tolerance: u64) {
    assert!(
        value.abs_diff(expected) <= tolerance,
        "{value} is not {expected} +- {tolerance}"
    );
}
