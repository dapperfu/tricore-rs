//! Internal signals between modules, which use no pad.
use crate::modules::Module;
use crate::wiring::ModuleId;
use periph_analog::names::{fast_trigger, group_gate, group_trigger};
use periph_flash::sbcu::SBCU_ERROR;
use periph_flash::smu::{alarm, smu_source};
use periph_system::signal::{scu_sink, scu_source, stm_sink, stm_source};
use periph_timer::ccu6::{CCU6_SR, CCU6_TRIG};
use periph_timer::gpt12::GPT12_T6OFL;
use sim_periph::{IrqLine, Port};
use std::collections::BTreeMap;

/// What leaves a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Source {
    Trigger(u16),
    Output(Port),
    /// A service request, as a pulse.
    Request(IrqLine),
}

/// What reaches a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sink {
    Trigger(u16),
    Input(Port),
}

pub(crate) type Routes = BTreeMap<(ModuleId, Source), Vec<(ModuleId, Sink)>>;

/// Source number of bit `bit` of the GTM line ADC_TRIG`line`.
const fn adc_trigger(line: u16, bit: u16) -> u16 {
    line * 12 + bit
}

/// Letters of the request inputs of the EVADC.
const A: u8 = 0;
const B: u8 = 1;
const C: u8 = 2;
const G: u8 = 6;
const H: u8 = 7;
const I: u8 = 8;
const J: u8 = 9;
const K: u8 = 10;
const L: u8 = 11;
const M: u8 = 12;

/// The upper GTM lines at the fast compare channels: channel, line, bit, input.
const SHARED: &[(u8, u16, u16, u8)] = &[
    (0, 3, 8, L),
    (1, 3, 9, L),
    (4, 3, 10, L),
    (5, 3, 11, L),
    (0, 4, 8, M),
    (1, 4, 9, M),
    (4, 4, 10, M),
    (5, 4, 10, M),
    (2, 1, 8, L),
    (3, 1, 9, L),
    (6, 1, 10, L),
    (7, 1, 11, L),
    (2, 2, 8, M),
    (3, 2, 9, M),
    (6, 2, 10, M),
    (7, 2, 11, M),
];

/// Input of the external request unit that STMIR0 of each system timer reaches.
const STM_REQUESTS: [&str; 6] = ["REQ1D", "REQ3D", "REQ5D", "REQ6E", "REQ7E", "REQ0E"];

/// Outputs of modules that other modules see by name, next to the pads.
const OUTPUTS: &[(&str, &str, &str, &str)] = &[
    ("CCU60", "COUT60", "SCU", "REQ0B"),
    ("CCU61", "COUT60", "SCU", "REQ1B"),
    ("GPT120", "T3OUT", "SCU", "REQ4C"),
    ("GPT120", "T6OUT", "SCU", "REQ5C"),
    ("EVADC", "FC0BFLOUT", "CCU60", "CTRAPC"),
    // For the output trigger selection MOSEL.
    ("CCU61", "CC60", "CCU60", "PEER_CC60"),
    ("CCU61", "CC61", "CCU60", "PEER_CC61"),
    ("CCU61", "CC62", "CCU60", "PEER_CC62"),
    ("CCU61", "COUT63", "CCU60", "PEER_COUT63"),
];

/// Trigger sources that reach an input with a name.
const INPUTS: &[(&str, u16, &str, &str)] = &[
    ("SCU", scu_source::CAPTURE_COMPARE, "CCU60", "T12HRA"),
    ("SCU", scu_source::CAPTURE_COMPARE, "CCU60", "T13HRA"),
    ("SCU", scu_source::CAPTURE_COMPARE, "CCU61", "T12HRA"),
    ("SCU", scu_source::CAPTURE_COMPARE, "CCU61", "T13HRA"),
    ("SCU", scu_source::ERU_PDOUT, "CCU60", "CTRAPD"),
    ("SCU", scu_source::ERU_PDOUT, "CCU60", "T12HRH"),
    ("SCU", scu_source::ERU_PDOUT + 1, "CCU61", "CTRAPD"),
    ("SCU", scu_source::ERU_PDOUT + 1, "CCU61", "T12HRH"),
    ("SCU", scu_source::ERU_PDOUT + 4, "CCU60", "CC62IND"),
    ("SCU", scu_source::ERU_PDOUT + 4, "GPT120", "T3INC"),
    ("SCU", scu_source::ERU_PDOUT + 5, "CCU61", "CC62IND"),
    ("SCU", scu_source::ERU_PDOUT + 6, "GPT120", "CAPINB"),
    ("CCU60", CCU6_SR + 2, "CCU61", "CCPOS0B"),
    ("CCU60", CCU6_SR + 2, "CCU61", "T12HRG"),
    ("CCU60", CCU6_SR + 2, "CCU61", "T13HRG"),
    ("CCU61", CCU6_SR + 2, "CCU60", "CCPOS0B"),
    ("CCU61", CCU6_SR + 2, "CCU60", "T12HRG"),
    ("CCU61", CCU6_SR + 2, "CCU60", "T13HRG"),
    ("CCU61", CCU6_SR + 1, "CCU60", "PEER_SR1"),
    ("CCU61", CCU6_SR + 3, "CCU60", "PEER_SR3"),
    ("GPT120", GPT12_T6OFL, "CCU60", "T12HRF"),
    ("GPT120", GPT12_T6OFL, "CCU60", "T13HRF"),
    ("GPT120", GPT12_T6OFL, "CCU61", "T12HRF"),
    ("GPT120", GPT12_T6OFL, "CCU61", "T13HRF"),
    ("GPT120", GPT12_T6OFL, "GTM", "T6OFL"),
];

/// Service requests that other modules see by name.
const REQUESTS: &[(&str, &str, &str, &str)] = &[
    ("CAN0", "INT12", "CCU61", "CC61IND"),
    ("CAN0", "INT15", "CCU61", "T13HRE"),
];

struct Builder<'a> {
    modules: &'a [Module],
    routes: Routes,
    /// Names that the model of an existing module does not know. The test `names` reads them.
    missing: Vec<String>,
}

impl Builder<'_> {
    fn id(&self, name: &str) -> Option<ModuleId> {
        self.modules.iter().position(|m| m.name == name)
    }
    fn port(&mut self, module: &str, name: &str) -> Option<Port> {
        let port = self.modules[self.id(module)?].model.get().port(name);
        if port.is_none() {
            self.missing.push(format!("{module}.{name}"));
        }
        port
    }
    fn exists(&self, name: &str) -> bool {
        let id = self.id("EVADC");
        id.is_some_and(|id| self.modules[id].model.get().port(name).is_some())
    }
    fn add(&mut self, from: &str, source: Source, to: &str, sink: Sink) {
        if let (Some(from), Some(to)) = (self.id(from), self.id(to)) {
            let sinks = self.routes.entry((from, source)).or_default();
            sinks.push((to, sink));
        }
    }
    fn trigger(&mut self, from: &str, source: u16, to: &str, sink: u16) {
        self.add(from, Source::Trigger(source), to, Sink::Trigger(sink));
    }
    /// To an input that the model knows by name. Without the input there is no route.
    fn input(&mut self, from: &str, source: u16, to: &str, name: &str) {
        if let Some(port) = self.port(to, name) {
            self.add(from, Source::Trigger(source), to, Sink::Input(port));
        }
    }
    fn output(&mut self, from: &str, output: &str, to: &str, input: &str) {
        if let (Some(source), Some(sink)) = (self.port(from, output), self.port(to, input)) {
            self.add(from, Source::Output(source), to, Sink::Input(sink));
        }
    }

    fn request(&mut self, from: &str, line: &str, to: &str, input: &str) {
        let line = self
            .id(from)
            .and_then(|id| self.modules[id].model.get().irq_line(line));
        if let (Some(line), Some(port)) = (line, self.port(to, input)) {
            self.add(from, Source::Request(line), to, Sink::Input(port));
        }
    }

    fn system(&mut self) {
        let modules = self.modules;
        for port in modules.iter().filter(|m| m.kind == "PORT") {
            let stop = periph_port::sink::EMERGENCY_STOP;
            self.trigger("SCU", scu_source::EMERGENCY_STOP, &port.name, stop);
        }
        for (n, request) in (0..).zip(STM_REQUESTS) {
            let stm = format!("STM{n}");
            self.trigger("SCU", scu_source::STM_KEEP + n, &stm, stm_sink::KEEP);
            self.trigger(&stm, stm_source::STMIR0, "SCU", scu_sink::STM_RESET + n);
            self.input(&stm, stm_source::STMIR0, "SCU", request);
            let watchdog = scu_source::ALARM_WATCHDOG + n;
            self.trigger("SCU", watchdog, "SMU", alarm(8, 10 + n));
        }
        let watchdog = scu_source::ALARM_WATCHDOG_SAFETY;
        self.trigger("SCU", watchdog, "SMU", alarm(8, 16));
        let any = scu_source::ALARM_ANY_WATCHDOG;
        self.trigger("SCU", any, "SMU", alarm(8, 17));
        let stop = scu_source::ALARM_EMERGENCY_STOP;
        self.trigger("SCU", stop, "SMU", alarm(8, 19));
        self.trigger("SBCU", SBCU_ERROR, "SMU", alarm(7, 20));
        for (source, sink) in [
            (smu_source::RESET, scu_sink::SMU_RESET),
            (smu_source::NMI, scu_sink::SMU_NMI),
            (smu_source::EMERGENCY_STOP, scu_sink::SMU_EMERGENCY_STOP),
        ] {
            self.trigger("SMU", source, "SCU", sink);
        }
    }

    fn converter_groups(&mut self) {
        for g in 0..12 {
            if !self.exists(&format!("G{g}CH0")) {
                continue;
            }
            let bit = u16::from(g);
            // The secondary groups 8 to 11 share the lines of the groups 0 to 3.
            let n = bit % 8;
            self.trigger(
                "SCU",
                scu_source::ERU_IOUT + n,
                "EVADC",
                group_trigger(g, H),
            );
            self.trigger("SCU", scu_source::ERU_PDOUT + n, "EVADC", group_gate(g, M));
            for (line, gate, trigger) in [(0, A, I), (1, B, J), (2, K, K), (3, L, L), (4, G, G)] {
                let source = adc_trigger(line, bit);
                self.trigger("GTM", source, "EVADC", group_gate(g, gate));
                self.trigger("GTM", source, "EVADC", group_trigger(g, trigger));
            }
            self.trigger("CCU60", CCU6_SR + 3, "EVADC", group_trigger(g, A));
            self.trigger("CCU61", CCU6_SR + 3, "EVADC", group_trigger(g, B));
            for (n, gate) in (0..3).zip(C..) {
                self.trigger("CCU60", CCU6_TRIG + n, "EVADC", group_gate(g, gate));
            }
        }
    }

    fn fast_channels(&mut self) {
        for n in 0..8 {
            if !self.exists(&format!("FC{n}CH0")) {
                continue;
            }
            let bit = u16::from(n);
            let own = [(n, 0, bit, I), (n, 1, bit, J), (n, 2, bit, K)];
            let shared = SHARED.iter().filter(|(fast, ..)| *fast == n);
            for &(_, line, bit, input) in own.iter().chain(shared) {
                let source = adc_trigger(line, bit);
                self.trigger("GTM", source, "EVADC", fast_trigger(n, input));
            }
        }
    }

    fn timers(&mut self) {
        for (from, source, to, name) in INPUTS {
            self.input(from, *source, to, name);
        }
        for (from, output, to, input) in OUTPUTS {
            self.output(from, output, to, input);
        }
        for (from, line, to, input) in REQUESTS {
            self.request(from, line, to, input);
        }
        for n in 12..16 {
            self.request("CAN0", &format!("INT{n}"), "GTM", &format!("INT_O{n}"));
        }
        for common in 0..2 {
            for n in 0..4 {
                let name = format!("C{common}SR{n}");
                self.request("EVADC", &name, "GTM", &name);
            }
        }
        for n in 0..8 {
            let source = scu_source::ERU_PDOUT + n;
            self.input("SCU", source, "GTM", &format!("PDOUT{n}"));
            let (flag, input) = (format!("FC{n}BFLOUT"), format!("FC{n}BFL"));
            if self.exists(&flag) {
                self.output("EVADC", &flag, "GTM", &input);
            }
        }
        for n in 0..4 {
            self.input("EVADC", n, "GTM", &format!("CBFLOUT{n}"));
        }
    }
}

/// Purpose: List the internal connections that the models support.
/// Constraints: The GTM and the EVADC chapters differ for two lines. ADC_TRIG4 goes to the group
/// inputs G as in the EVADC chapter and the iLLD, not to L, which ADC_TRIG3 has. The fast channels
/// 6 and 7 take ADC_TRIG2[10] and [11] at input M as in the GTM chapter. Without a route are:
/// the GTM triggers of the CCU6 and of the SCU, and everything of modules without a model.
/// Requirements: None
/// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: AURIX TC37x User's Manual V2.0.0, tables 48, 241, 249, 250 and 266
/// Reference: AURIX TC39x-B User's Manual V2.0.0, tables 340 and 365
pub(crate) fn build(modules: &[Module]) -> Routes {
    builder(modules).routes
}

fn builder(modules: &[Module]) -> Builder<'_> {
    let mut builder = Builder {
        modules,
        routes: Routes::new(),
        missing: Vec::new(),
    };
    builder.system();
    builder.converter_groups();
    builder.fast_channels();
    builder.timers();
    builder
}

#[cfg(test)]
pub(crate) fn missing(modules: &[Module]) -> Vec<String> {
    builder(modules).missing
}
