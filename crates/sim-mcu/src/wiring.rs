//! Pads and the tables that connect signals, pads and service requests to the models.
use crate::McuOptions;
use crate::modules::Module;
use periph_port::{
    LvdsControl, LvdsKind, PadSource, PadSpec, PadType, PortDef, SELECT_CONTROLLER, build_bank,
    port_pin,
};
use sim_definition::{Device, Pad, PadKind as PadClass};
use sim_kernel::SimTime;
use sim_pads::{BankId, Fabric, FabricUpdate, PadConfig, PadId, PadKind, Pull, SignalId};
use sim_periph::{IrqLine, Port};
use std::collections::BTreeMap;

/// Position of a module in the list of the device.
pub(crate) type ModuleId = usize;

/// A port of a module.
pub(crate) type End = (ModuleId, Port);

/// Number of an output port of a module among the signals of the pads.
pub(crate) fn signal((module, port): End) -> SignalId {
    SignalId((module as u32) << 16 | u32::from(port.0))
}

/// Output select of the reset pins, which have no port module.
const DIRECT: u8 = 1;
/// The reset input. A low level holds the device in reset.
pub(crate) const PORST: &str = "PORST";

/// The fixed connections of a device.
pub(crate) struct Wiring {
    pub bank: BankId,
    pub names: Vec<String>,
    /// By pad: the modules that see its level.
    pub digital: Vec<Vec<End>>,
    /// By pad: the modules that see its voltage.
    pub analog: Vec<Vec<End>>,
    /// The pad of a pin of a port module.
    pub pins: BTreeMap<(ModuleId, u8), PadId>,
    /// SRC register number of a service request.
    pub requests: BTreeMap<(ModuleId, IrqLine), u16>,
    pub porst: Option<PadId>,
}

fn find(modules: &[Module], name: &str) -> Option<ModuleId> {
    modules.iter().position(|m| m.name == name)
}

/// A port of a model by the names of the definition.
fn end(modules: &[Module], module: &str, name: &str) -> Option<End> {
    let id = find(modules, module)?;
    Some((id, modules[id].model.get().port(name)?))
}

/// The pad of a differential output with the inverted signal: `SCLKN` next to `SCLKP`.
fn complement(name: &str) -> bool {
    name.ends_with('N') && !name.ends_with("EN")
}

fn pad_type(pad: &Pad) -> PadType {
    match pad.buffer.as_deref().unwrap_or("") {
        "D" => PadType::ClassD,
        "S" => PadType::ClassS,
        "RFAST" => PadType::RFast,
        b if b.contains("FAST") => PadType::Fast,
        _ => PadType::Slow,
    }
}

fn spec(modules: &[Module], pad: &Pad, bonded: bool, pairs: &[LvdsControl]) -> PadSpec {
    let mut sources = BTreeMap::new();
    for output in &pad.out {
        // With alternate output 0 a module takes the pad from its port. Of these modules only
        // the SMU has a model.
        let select = match output.alt {
            0 if output.signal.module == "SMU" => SELECT_CONTROLLER,
            0 => continue,
            alt => alt,
        };
        if let Some(end) = end(modules, &output.signal.module, &output.signal.name) {
            let source = PadSource {
                signal: signal(end),
                complement: complement(&output.signal.name),
            };
            sources.entry(select).or_insert(source);
        }
    }
    let place = port_pin(&pad.name);
    if let Some((port, pin)) = place
        && let Some(id) = find(modules, &format!("P{port:02}"))
    {
        let source = PadSource {
            signal: signal((id, Port(pin.into()))),
            complement: false,
        };
        sources.insert(0, source);
    }
    let partner = place.and_then(|(port, pin)| {
        let pair = pairs
            .iter()
            .find(|p| p.kind != LvdsKind::Supply && p.pins.0 == pin)?;
        Some(format!("P{port:02}.{}", pair.pins.1))
    });
    PadSpec {
        name: pad.name.clone(),
        kind: match pad.kind {
            _ if !bonded => PadKind::Unbonded,
            PadClass::Gpio => PadKind::Drivable,
            PadClass::Input | PadClass::Analog => PadKind::InputOnly,
        },
        pad_type: pad_type(pad),
        domain: pad.domain.clone().unwrap_or_else(|| "VEXT".into()),
        analog: !pad.analog.is_empty(),
        rgmii_input: pad.buffer.as_deref().is_some_and(|b| b.contains("RGMII")),
        lvds_partner: partner,
        sources,
    }
}

/// ESR0, ESR1 and PORST, which the pin tables of the ports do not have.
fn reset_pin(modules: &[Module], name: &str) -> PadSpec {
    let source = end(modules, "SCU", name).map(|end| {
        let source = PadSource {
            signal: signal(end),
            complement: false,
        };
        (DIRECT, source)
    });
    PadSpec {
        name: name.into(),
        kind: if source.is_some() {
            PadKind::Drivable
        } else {
            PadKind::InputOnly
        },
        pad_type: PadType::Porst,
        domain: "VEXT".into(),
        analog: false,
        rgmii_input: false,
        lvds_partner: None,
        sources: source.into_iter().collect(),
    }
}

/// The reset pins are inputs with a pull-up, so that a device without a board runs. On a board the
/// supply monitor and its pull-up drive them.
fn reset_pin_config(spec: &PadSpec) -> PadConfig {
    PadConfig {
        select: DIRECT,
        output_enable: !spec.sources.is_empty(),
        input_enable: true,
        hysteresis: true,
        pull_enable: true,
        pull: Pull::Up,
        ..PadConfig::default()
    }
}

/// The pads, their connections, and the first levels, which the modules must still get.
pub(crate) type Pads = (Fabric, Wiring, Vec<FabricUpdate>);

/// Purpose: Create the pads of a device and connect them to the modules by the names in its
/// definition.
/// Rationale: A level goes to all modules on a pad, because each module selects its own input.
/// Constraints: A name without a port in the model stays unconnected. The test `names` lists them.
/// Requirements: None
/// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
pub(crate) fn connect(
    device: &Device,
    modules: &[Module],
    options: &McuOptions,
) -> Result<Pads, String> {
    let family = crate::modules::family(device)?;
    let package = match options.package.as_deref() {
        None => None,
        Some(name) => Some(device.package(name).ok_or_else(|| {
            let known: Vec<_> = device.packages.iter().map(|p| p.package.as_str()).collect();
            let known = known.join(", ");
            format!("{} has no package {name}, only {known}", device.name())
        })?),
    };
    let mut specs = Vec::new();
    for pad in &device.pads.pad {
        let bonded = package.is_none_or(|p| p.is_bonded(&pad.name));
        let port = port_pin(&pad.name).and_then(|(port, _)| PortDef::new(family, port, 0));
        let pairs = port.map(|p| p.lvds).unwrap_or_default();
        specs.push(spec(modules, pad, bonded, &pairs));
    }
    let port_pads = specs.len();
    specs.extend(["ESR0", "ESR1", PORST].map(|name| reset_pin(modules, name)));

    let volts = options.vext_microvolts;
    let supplies = specs.iter().map(|s| (s.domain.clone(), volts)).collect();
    let bank = build_bank(&specs, &supplies, options.pad_delays).map_err(|e| e.to_string())?;
    let ids: Vec<PadId> = bank.pads().collect();
    let porst = bank.pad_id(PORST);
    let mut fabric = Fabric::new();
    let (bank, update) = fabric
        .add_bank(SimTime::ZERO, "", bank)
        .map_err(|e| e.to_string())?;
    let mut levels = vec![update];
    for (spec, id) in specs.iter().zip(&ids).skip(port_pads) {
        let update = fabric.configure(SimTime::ZERO, bank, *id, reset_pin_config(spec));
        levels.push(update.map_err(|e| e.to_string())?);
    }

    let mut wiring = Wiring {
        bank,
        names: specs.iter().map(|s| s.name.clone()).collect(),
        digital: vec![Vec::new(); specs.len()],
        analog: vec![Vec::new(); specs.len()],
        pins: BTreeMap::new(),
        requests: BTreeMap::new(),
        porst,
    };
    for (n, pad) in device.pads.pad.iter().enumerate() {
        let ends = |signals: &[sim_definition::Signal]| {
            let signals = signals.iter();
            let found = signals.filter_map(|s| end(modules, &s.module, &s.name));
            found.collect::<Vec<End>>()
        };
        wiring.digital[n] = ends(&pad.inputs);
        wiring.analog[n] = ends(&pad.analog);
        // The timer input matrix has the pads under their own names.
        wiring.digital[n].extend(end(modules, "GTM", &pad.name));
        if let Some((port, pin)) = port_pin(&pad.name)
            && let Some(id) = find(modules, &format!("P{port:02}"))
        {
            wiring.digital[n].push((id, Port(pin.into())));
            wiring.pins.insert((id, pin), ids[n]);
        }
        for list in [&mut wiring.digital[n], &mut wiring.analog[n]] {
            list.sort_unstable();
            list.dedup();
        }
    }
    for (n, spec) in specs.iter().enumerate().skip(port_pads) {
        wiring.digital[n].extend(end(modules, "SCU", &spec.name));
        // ESR0 and ESR1 are inputs of the external request unit too.
        let request = match spec.name.as_str() {
            "ESR0" => "REQ6B",
            "ESR1" => "REQ7B",
            _ => continue,
        };
        wiring.digital[n].extend(end(modules, "SCU", request));
    }
    for request in &device.requests {
        if let Some(id) = find(modules, &request.module)
            && let Some(line) = modules[id].model.get().irq_line(&request.line)
        {
            wiring.requests.insert((id, line), request.index);
        }
    }
    Ok((fabric, wiring, levels))
}
