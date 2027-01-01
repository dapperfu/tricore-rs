//! Checks that span several entries or files.

use std::collections::{BTreeMap, BTreeSet};

use crate::board::{Board, Net};
use crate::device::{Device, DeviceTexts, normal_pad_name};
use crate::error::{Problem, Report};
use crate::schema::{DeviceFile, Package, Pad, PadKind, RequestFile, SCHEMA, Signal};

/// The debug port. Its signals appear at pads, but it has no registers.
const DEBUG_PORT: &str = "OCDS";
/// A reserved value of a GTM input or output multiplexer.
const RESERVED: &str = "-";

fn schema(report: &mut Report, found: u32) {
    if found != SCHEMA {
        report.add("schema", format!("is {found}, this version reads {SCHEMA}"));
    }
}

fn modules(silicon: &DeviceFile) -> BTreeSet<&str> {
    silicon.peripheral.iter().map(|p| p.name.as_str()).collect()
}

pub(crate) fn requests(file: &RequestFile, silicon: &DeviceFile, name: &str) -> Vec<Problem> {
    let mut report = Report::new(name);
    schema(&mut report, file.schema);
    same_device(&mut report, &file.name, silicon);
    let modules = modules(silicon);
    let mut indices = BTreeMap::new();
    let mut lines = BTreeSet::new();
    for r in &file.request {
        let entry = format!("request {}", r.register);
        if let Some(other) = indices.insert(r.index, &r.register) {
            report.add(&entry, format!("has index {} like {other}", r.index));
        }
        if !lines.insert((&r.module, &r.line)) {
            report.add(&entry, format!("repeats {} {}", r.module, r.line));
        }
        if !modules.contains(r.module.as_str()) {
            report.add(&entry, format!("names unknown module {}", r.module));
        }
    }
    report.unique("request", file.request.iter().map(|r| r.register.as_str()));
    report.finish()
}

fn same_device(report: &mut Report, name: &str, silicon: &DeviceFile) {
    if name != silicon.name {
        report.add("name", format!("is {name}, expected {}", silicon.name));
    }
}

pub(crate) fn device(device: &Device, texts: DeviceTexts<'_>) -> Vec<Problem> {
    let mut problems = silicon(device, texts.device.file);
    problems.extend(pads(device, texts.pads.file));
    for (package, text) in device.packages.iter().zip(texts.packages) {
        problems.extend(self::package(package, device, text.file));
    }
    problems
}

fn silicon(device: &Device, file: &str) -> Vec<Problem> {
    let mut report = Report::new(file);
    let silicon = &device.silicon;
    schema(&mut report, silicon.schema);
    report.unique("cpu", silicon.cpu.iter().map(|c| c.name.as_str()));
    report.unique("memory", silicon.memory.iter().map(|m| m.name.as_str()));
    let names = silicon.peripheral.iter().map(|p| p.name.as_str());
    report.unique("peripheral", names);
    for m in &silicon.memory {
        if let Some(owner) = &m.owner
            && !silicon.cpu.iter().any(|c| c.name == *owner)
        {
            report.add(
                format!("memory {}", m.name),
                format!("belongs to unknown {owner}"),
            );
        }
    }
    for v in &silicon.variant {
        let entry = format!("variant {}", v.name);
        if v.cpus as usize > silicon.cpu.len() {
            report.add(&entry, format!("has {} CPUs, the device fewer", v.cpus));
        }
        if device.package(&v.package).is_none() {
            report.add(&entry, format!("names unknown package {}", v.package));
        }
    }
    ranges(&mut report, silicon);
    report.finish()
}

fn ranges(report: &mut Report, silicon: &DeviceFile) {
    let memories = silicon
        .memory
        .iter()
        .flat_map(|m| m.bases().map(move |base| (base, m.size, "memory", &m.name)));
    let peripherals = silicon
        .peripheral
        .iter()
        .map(|p| (p.base, p.size, "peripheral", &p.name));
    let mut ranges: Vec<_> = memories.chain(peripherals).collect();
    ranges.sort();
    let mut previous: Option<(u64, &String)> = None;
    for (base, size, table, name) in ranges {
        let entry = format!("{table} {name}");
        let end = u64::from(base) + u64::from(size);
        if size == 0 {
            report.add(&entry, "has size 0");
        }
        if end > 1 << 32 {
            report.add(&entry, "ends past the address space");
        }
        if let Some((_, other)) = previous.filter(|(reach, _)| u64::from(base) < *reach) {
            report.add(&entry, format!("overlaps {other} at {base:#010X}"));
        }
        if previous.is_none_or(|(reach, _)| end > reach) {
            previous = Some((end, name));
        }
    }
}

fn pads(device: &Device, file: &str) -> Vec<Problem> {
    let mut report = Report::new(file);
    let pads = &device.pads;
    schema(&mut report, pads.schema);
    same_device(&mut report, &pads.name, &device.silicon);
    let analog = pads.pad.iter().filter_map(|p| p.analog_name.as_deref());
    report.unique(
        "pad",
        pads.pad.iter().map(|p| p.name.as_str()).chain(analog),
    );
    let modules = modules(&device.silicon);
    for pad in &pads.pad {
        self::pad(&mut report, pad, device, &modules);
    }
    outputs(&mut report, device);
    inputs(&mut report, device);
    report.finish()
}

fn pad(report: &mut Report, pad: &Pad, device: &Device, modules: &BTreeSet<&str>) {
    let entry = format!("pad {}", pad.name);
    if normal_pad_name(&pad.name).as_ref() != Some(&pad.name) {
        report.add(&entry, "is not P<two digits>.<pin> or AN<n>");
        return;
    }
    match pad.port_pin() {
        Some((port, pin)) => {
            let module = device.peripheral(&format!("P{port:02}"));
            let pins = module.and_then(|m| m.instance.get("pins"));
            if pins.is_none_or(|mask| mask.checked_shr(pin.into()).unwrap_or(0) & 1 == 0) {
                report.add(&entry, "is no pin of its port");
            }
        }
        None if pad.kind != PadKind::Analog => report.add(&entry, "has no port pin"),
        None => {}
    }
    if pad.kind != PadKind::Gpio && !pad.out.is_empty() {
        report.add(&entry, "has outputs but no driver");
    }
    let signals = pad.out.iter().map(|o| &o.signal);
    for signal in signals.chain(&pad.inputs).chain(&pad.analog) {
        if signal.module != DEBUG_PORT && !modules.contains(signal.module.as_str()) {
            report.add(&entry, format!("{signal} names an unknown module"));
        }
    }
    for alt in 1..=7 {
        let sources: Vec<&Signal> = pad.alt(alt).collect();
        for other in sources.iter().skip(1) {
            // Two signals of one module are its own multiplexer: GETH TXEN and TXCTL.
            if other.module != sources[0].module || *other == sources[0] {
                report.add(&entry, format!("ALT{alt} has {} and {other}", sources[0]));
            }
        }
    }
}

/// TOUT table and pad table must name the same connections.
fn outputs(report: &mut Report, device: &Device) {
    let mut seen = BTreeSet::new();
    for tout in &device.pads.tout {
        let entry = format!("tout {}", tout.number);
        if !seen.insert(tout.number) {
            report.add(&entry, "is listed twice");
        }
        let signal = format!("TOUT{}", tout.number);
        for name in &tout.pads {
            let found = device.pad(name);
            if !found.is_some_and(|p| p.alt(1).any(|s| s.name == signal)) {
                report.add(&entry, format!("pad {name} has no {signal}"));
            }
        }
        for source in &tout.source {
            if !is_timer_channel(source) {
                report.add(&entry, format!("source {source} is no timer channel"));
            }
        }
    }
    for pad in &device.pads.pad {
        for signal in pad.out.iter().map(|o| &o.signal) {
            let Some(number) = signal.name.strip_prefix("TOUT") else {
                continue;
            };
            let tout = number.parse().ok().and_then(|n| device.tout(n));
            if !tout.is_some_and(|t| t.pads.contains(&pad.name)) {
                report.add(
                    format!("pad {}", pad.name),
                    format!("{signal} is not in tout"),
                );
            }
        }
    }
}

/// `TOM0_8`, `ATOM1_7N` or reserved.
fn is_timer_channel(source: &str) -> bool {
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    source == RESERVED
        || source
            .trim_start_matches('A')
            .strip_prefix("TOM")
            .map(|rest| rest.strip_suffix('N').unwrap_or(rest))
            .and_then(|rest| rest.split_once('_'))
            .is_some_and(|(module, channel)| number(module) && number(channel))
}

fn inputs(report: &mut Report, device: &Device) {
    let mut seen = BTreeSet::new();
    for tim in &device.pads.tim {
        let entry = format!("tim {}.{}", tim.tim, tim.channel);
        if !seen.insert((tim.tim, tim.channel)) {
            report.add(&entry, "is listed twice");
        }
        for source in &tim.source {
            if normal_pad_name(source).is_some() && device.pad(source).is_none() {
                report.add(&entry, format!("names unknown pad {source}"));
            }
        }
    }
}

fn package(package: &Package, device: &Device, file: &str) -> Vec<Problem> {
    let mut report = Report::new(file);
    schema(&mut report, package.schema);
    if package.device != device.name() {
        report.add("device", format!("is not {}", device.name()));
    }
    report.unique("pad", package.pads.iter().map(String::as_str));
    for name in &package.pads {
        if device.pad(name).is_none_or(|p| p.name != *name) {
            report.add(format!("pad {name}"), "is no pad of the device");
        }
    }
    let pins = package.pin.values().map(String::as_str);
    report.unique("pin", pins.filter(|n| normal_pad_name(n).is_some()));
    for (pin, name) in &package.pin {
        if normal_pad_name(name).is_some() && !package.is_bonded(name) {
            report.add(format!("pin {pin}"), format!("{name} is not in pads"));
        }
    }
    report.finish()
}

/// Checks of a board against its device.
pub(crate) fn board(board: &Board, device: &Device, file: &str) -> Vec<Problem> {
    let mut report = Report::new(file);
    schema(&mut report, board.schema);
    let Some(package) = device.package(&board.package) else {
        report.add("package", format!("{} is unknown", board.package));
        return report.finish();
    };
    if let Some(variant) = &board.variant {
        let mut parts = device.silicon.variant.iter();
        if !parts.any(|v| v.name == *variant && v.package == board.package) {
            let message = format!("{variant} does not exist in {}", board.package);
            report.add("variant", message);
        }
    }
    let mut check = Wiring {
        report,
        device,
        package,
    };
    for pad in board.straps.keys() {
        check.pad("straps", pad);
    }
    for led in &board.led {
        check.net(&format!("led {}", led.name), &led.pad);
    }
    for button in &board.button {
        check.net(&format!("button {}", button.name), &button.pad);
    }
    for pot in &board.potentiometer {
        check.net(&format!("potentiometer {}", pot.name), &pot.pad);
    }
    for part in &board.component {
        let entry = format!("component {}", part.name);
        for pad in part.control.values() {
            check.pad(&entry, pad);
        }
        for (signal, pad) in &part.signals {
            let module = part.module.as_deref().unwrap_or_default();
            let found = check.pad(&entry, pad);
            if found.is_some_and(|p| !p.carries(module, signal)) {
                let message = format!("{pad} does not carry {module}.{signal}");
                check.report.add(&entry, message);
            }
        }
    }
    for connector in &board.connector {
        let mut numbers = BTreeSet::new();
        for pin in &connector.pin {
            let entry = format!("connector {}.{}", connector.name, pin.number);
            if !numbers.insert(pin.number) {
                check.report.add(&entry, "is listed twice");
            }
            for net in &pin.net {
                check.net(&entry, net);
            }
        }
    }
    let mut report = check.report;
    report.unique("led", board.led.iter().map(|l| l.name.as_str()));
    report.unique("button", board.button.iter().map(|b| b.name.as_str()));
    report.unique("component", board.component.iter().map(|c| c.name.as_str()));
    report.unique("connector", board.connector.iter().map(|c| c.name.as_str()));
    report.finish()
}

struct Wiring<'a> {
    report: Report<'a>,
    device: &'a Device,
    package: &'a Package,
}

impl<'a> Wiring<'a> {
    fn net(&mut self, entry: &str, net: &Net) {
        if let Net::Pad(name) = net {
            self.pad(entry, name);
        }
    }

    fn pad(&mut self, entry: &str, name: &str) -> Option<&'a Pad> {
        let pad = self.device.pad(name);
        match pad {
            None => self
                .report
                .add(entry, format!("{name} is no pad of the device")),
            Some(pad) if !self.package.is_bonded(&pad.name) => {
                let message = format!("{name} is not bonded in {}", self.package.package);
                self.report.add(entry, message);
            }
            Some(_) => {}
        }
        pad
    }
}
