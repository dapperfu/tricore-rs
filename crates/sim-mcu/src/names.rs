//! Every name of a modeled module in the definitions must mean something to the model.
use crate::McuOptions;
use crate::modules;
use std::collections::BTreeSet;

/// Names without a counterpart in the model, as prefixes of `MODULE.NAME`, with the reason. `#`
/// stands for any number.
const EXCEPTIONS: &[(&str, &str)] = &[
    ("CAN#.ECTT", "external trigger of TTCAN, not modeled"),
    (
        "CBS.",
        "trigger pins and requests of the debug system, not modeled",
    ),
    (
        "DAM#.",
        "the storage block has registers but raises no requests",
    ),
    ("DMU.FDEST", "test pin of the flash"),
    ("DOM#.SR", "the crossbar records no errors"),
    (
        "GTM.AEIIRQ",
        "errors of the register bus of the GTM, not modeled",
    ),
    ("GTM.ARUIRQ", "ARU, not modeled"),
    ("GTM.BRCIRQ", "BRC, not modeled"),
    ("GTM.CLK", "clock outputs of the CMU, not modeled"),
    ("GTM.CMBIRQ", "CMP and MON, not modeled"),
    ("GTM.DPLL", "DPLL, not modeled"),
    ("GTM.DTM", "dead time modules, not modeled"),
    ("GTM.ERR", "error request of the GTM, not modeled"),
    ("GTM.MCS", "MCS, not modeled"),
    ("GTM.PSM", "FIFO of the GTM, not modeled"),
    ("GTM.SPEIRQ", "SPE, not modeled"),
    (
        "GTM.TOUT122",
        "TC36x: in the data sheet, but without a source in the appendix",
    ),
    ("GTM.TOUT125", "TC36x: like TOUT122"),
    ("GTM.TOUT126", "TC36x: like TOUT122"),
    ("GTM.TOUT127", "TC36x: like TOUT122"),
    ("INT.GPSR", "the router requests these itself"),
    ("IOM.PIN", "the IOM has registers but compares no pins"),
    (
        "MTU.DONE",
        "the model raises no request at the end of a test",
    ),
    ("PMS.", "wake-up, DCDC and supply events, not modeled"),
    ("QSPI#.HC", "high speed capture, not modeled"),
    ("SCU.EXTCLK", "the clock outputs make no edges"),
    (
        "SCU.PAD_SYSCLK",
        "the clock comes from the options, not from a pad",
    ),
];

fn general(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        match c {
            '0'..='9' if out.ends_with('#') => {}
            '0'..='9' => out.push('#'),
            _ => out.push(c),
        }
    }
    out
}

/// Names of the definition of a device that its models do not have.
fn unresolved(device: &str) -> BTreeSet<String> {
    let device = sim_definition::device(device).unwrap();
    let modules = modules::build(device, &McuOptions::default()).unwrap();
    let find = |name: &str| {
        let module = modules.iter().find(|m| m.name == name);
        module.map(|m| m.model.get())
    };
    let pads = device.pads.pad.iter();
    let signals = pads.flat_map(|pad| {
        let outputs = pad.out.iter().map(|o| &o.signal);
        outputs.chain(&pad.inputs).chain(&pad.analog)
    });
    let signals = signals
        .filter(|s| find(&s.module).is_some_and(|m| m.port(&s.name).is_none()))
        .map(|s| format!("{}.{}", s.module, s.name));
    let requests = device
        .requests
        .iter()
        .filter(|r| find(&r.module).is_some_and(|m| m.irq_line(&r.line).is_none()))
        .map(|r| format!("{}.{}", r.module, r.line));
    signals.chain(requests).collect()
}

#[test]
fn all_names_of_modeled_modules_resolve() {
    let mut used = BTreeSet::new();
    for device in ["TC33x", "TC36x", "TC37x", "TC38x", "TC39x"] {
        for name in unresolved(device) {
            let general = general(&name);
            let exception = EXCEPTIONS
                .iter()
                .find(|e| general.starts_with(e.0) || name.ends_with(e.0));
            let exception = exception.unwrap_or_else(|| panic!("{device}: {name}"));
            used.insert(exception.0);
        }
    }
    for (prefix, reason) in EXCEPTIONS {
        assert!(used.contains(prefix), "{prefix} resolves now: {reason}");
    }
}

/// The internal connections name ports too. A misspelled one would be dropped silently.
#[test]
fn the_internal_connections_exist() {
    // The TC33x has no fast compare channels, and no EVADC flag at a timer input. Only its GTM takes the
    // overflow of GPT12 T6.
    let overflow = ["GTM.T6OFL"];
    let small = [
        "EVADC.FC0BFLOUT",
        "GTM.CBFLOUT0",
        "GTM.CBFLOUT1",
        "GTM.CBFLOUT2",
        "GTM.CBFLOUT3",
    ];
    for (device, absent) in [
        ("TC33x", &small[..]),
        ("TC36x", &overflow),
        ("TC37x", &overflow),
        ("TC38x", &overflow),
        ("TC39x", &overflow),
    ] {
        let definition = sim_definition::device(device).unwrap();
        let modules = modules::build(definition, &McuOptions::default()).unwrap();
        assert_eq!(crate::routes::missing(&modules), absent, "{device}");
    }
}
