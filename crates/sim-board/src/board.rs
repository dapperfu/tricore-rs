//! A device on a board, with everything that is connected to its pads.

use crate::action::{Action, PadFault, Stimulus};
use crate::names;
use crate::parts::{AnyPart, CanBus, CanNode, Eeprom, SpiDevice, Terminal, digital};
use crate::quantity;
use crate::state::{Listener, Pin, Slot, State, Tap};
use crate::wave::{Trace, Wave};
use periph_serial::wire::SpiFormat;
use sim_definition::{Device, Net};
use sim_kernel::{Rate, SimTime};
use sim_mcu::{Boot, Mcu, McuOptions, Observer, Silent, Stop};
use sim_nets::{Drive, EndpointId, Fault, NetGraph, NetId, NetState, NetValue, Strength};
use sim_pads::{Fabric, FabricUpdate, PadConfig, PadError};
use sim_periph::ResetKind;
use std::collections::BTreeMap;

/// How often parts may answer each other at one instant.
const MAX_ROUNDS: u32 = 1000;
/// Clock of the CAN node of the user. Every usual bit rate divides it.
/// The usual supply of a bare device.
const VEXT: i64 = 3_300_000;

/// What a board is built with. Names of pads are those of [`Board::resolve`].
#[derive(Clone, Debug)]
pub struct BoardOptions {
    pub boot: Boot,
    pub pad_delays: bool,
    pub allow_unsupported: bool,
    /// Package of a bare device.
    pub package: Option<String>,
    /// Supply of the pads in microvolts. A board knows its own.
    pub vext: Option<i64>,
    pub baud: u64,
    /// Terminals in addition to those of the board: `TX` pad and `RX` pad of the chip.
    pub terminals: Vec<(String, String)>,
    /// Transceivers in addition to those of the board.
    pub transceivers: Vec<CanPads>,
    /// Parts of the board to leave out.
    pub unplugged: Vec<String>,
    /// Changes that a recording can hold.
    pub trace_limit: usize,
}

impl Default for BoardOptions {
    fn default() -> Self {
        BoardOptions {
            boot: Boot::Header,
            pad_delays: false,
            allow_unsupported: false,
            package: None,
            vext: None,
            baud: 115_200,
            terminals: Vec::new(),
            transceivers: Vec::new(),
            unplugged: Vec::new(),
            trace_limit: Trace::DEFAULT_LIMIT,
        }
    }
}

/// A transceiver between two pads of the chip and a CAN bus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CanPads {
    /// Name of the bus. Transceivers with the same name share one.
    pub network: String,
    pub txd: String,
    pub rxd: String,
}

/// The bus of a transceiver without another name. The boards use it too.
pub const CAN_NETWORK: &str = "CAN";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedState {
    On,
    Off,
    /// The level is not known, the polarity is not known, or the net has no model.
    Unknown,
}

impl LedState {
    /// Purpose: Tell whether an LED on a net lights.
    /// Rationale: The pull inside a pad has the level but not the current for an LED.
    pub fn of(net: NetState, active_high: bool) -> Self {
        let dark = net.strength.is_none_or(|s| s == Strength::Weak);
        match net.value {
            _ if dark => LedState::Off,
            NetValue::Digital(level) => match level.known() {
                Some(level) if level == active_high => LedState::On,
                Some(_) => LedState::Off,
                None => LedState::Unknown,
            },
            NetValue::Analog(_) => LedState::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LedStatus {
    pub name: String,
    pub net: String,
    /// The level that lights it, if known.
    pub active_high: Option<bool>,
    pub state: LedState,
}

/// A device on a board.
///
/// Purpose: Connect the pads of the device to what a user sees and touches: LEDs, buttons, a
/// potentiometer, a terminal, a CAN bus, resistors, wires and defects.
/// Rationale: Every part is a driver or a listener on the net of a pad. So it only sees what the
/// firmware brought out through the port configuration, and a defect on a pad reaches it.
/// Constraints: A part that changes a level in the middle of a run ends the slice of the device
/// at that instant, so the order of events does not depend on the length of slices.
/// Requirements: None
/// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
pub struct Board {
    definition: Option<&'static sim_definition::Board>,
    device: &'static Device,
    package: Option<String>,
    mcu: Mcu,
    /// Nets by pad.
    nets: BTreeMap<String, NetId>,
    state: State,
}

impl Board {
    /// A board by its name.
    pub fn new(name: &str, options: BoardOptions) -> Result<Self, String> {
        let board = sim_definition::board(name).map_err(|e| e.to_string())?;
        let device = sim_definition::device(&board.device).map_err(|e| e.to_string())?;
        Self::build(Some(board), device, options)
    }

    /// A device without a board.
    pub fn bare(name: &str, options: BoardOptions) -> Result<Self, String> {
        let device = sim_definition::device(name).map_err(|e| e.to_string())?;
        Self::build(None, device, options)
    }

    fn build(
        definition: Option<&'static sim_definition::Board>,
        device: &'static Device,
        options: BoardOptions,
    ) -> Result<Self, String> {
        let package = options
            .package
            .clone()
            .or_else(|| definition.map(|b| b.package.clone()));
        let io = definition.and_then(|b| b.io_millivolts);
        let vext = options.vext.or(io.map(|mv| i64::from(mv) * 1000));
        let mcu = Mcu::new(
            device,
            McuOptions {
                package: package.clone(),
                crystal_hz: definition.map(|b| b.crystal_hz.into()),
                boot: options.boot,
                pad_delays: options.pad_delays,
                vext_microvolts: vext.unwrap_or(VEXT),
                allow_unsupported: options.allow_unsupported,
            },
        )?;
        let nets = pad_nets(&mcu);
        let state = State {
            trace: Trace::new(options.trace_limit),
            ..State::default()
        };
        let mut board = Board {
            definition,
            device,
            package,
            mcu,
            nets,
            state,
        };
        board.place_parts(&options)?;
        Ok(board)
    }

    fn place_parts(&mut self, options: &BoardOptions) -> Result<(), String> {
        let baud = Rate::hz(options.baud).ok_or("the baud rate is 0")?;
        let mut terminals = Vec::new();
        let mut networks: BTreeMap<String, Vec<(String, String, Option<String>)>> = BTreeMap::new();
        let mut eeproms = Vec::new();
        if let Some(board) = self.definition {
            let parts = board.component.iter().map(|c| &c.name);
            let parts: Vec<_> = parts
                .chain(board.potentiometer.iter().map(|p| &p.name))
                .collect();
            if let Some(name) = options.unplugged.iter().find(|n| !parts.contains(n)) {
                return Err(format!("{} has no part `{name}` to unplug", board.name));
            }
            let fitted = board.component.iter().filter(|c| c.fitted);
            for c in fitted.clone() {
                let pads = (c.signals.get("SCL"), c.signals.get("SDA"));
                if let (Some(Eeprom::PART), (Some(scl), Some(sda))) = (c.part.as_deref(), pads) {
                    // The resistors belong to the board and stay when the part is unplugged.
                    for pad in [scl, sda] {
                        self.source(&format!("pull-up on {pad}"), pad, Drive::resistor(true))?;
                    }
                    if !options.unplugged.contains(&c.name) {
                        eeproms.push((c.name.clone(), scl.clone(), sda.clone()));
                    }
                }
            }
            for c in fitted.filter(|c| !options.unplugged.contains(&c.name)) {
                let pad = |start: &str| {
                    let mut pads = c.signals.iter().filter(|(s, _)| s.starts_with(start));
                    pads.next().map(|(_, pad)| pad.clone())
                };
                match (c.kind.as_str(), pad("TX"), pad("RX")) {
                    ("uart", Some(tx), Some(rx)) => terminals.push((c.name.clone(), tx, rx)),
                    ("can", Some(tx), Some(rx)) => {
                        let pads = (tx, rx, c.control.get("STB").cloned());
                        networks.entry(c.name.clone()).or_default().push(pads);
                    }
                    _ => {}
                }
            }
            for (pad, level) in &board.straps {
                let level = *level == sim_definition::Level::High;
                self.source(&format!("strap on {pad}"), pad, Drive::resistor(level))?;
            }
            let aref = board.aref_millivolts.or(board.io_millivolts);
            for pot in &board.potentiometer {
                if let (Net::Pad(pad), Some(aref)) = (&pot.pad, aref)
                    && !options.unplugged.contains(&pot.name)
                {
                    // Nobody knows where it stands, so it starts in the middle.
                    let middle = Drive::analog(i64::from(aref) * 500);
                    self.source(&pot.name, pad, middle)?;
                }
            }
        }
        for (n, (tx, rx)) in options.terminals.iter().enumerate() {
            let pads = (self.resolve(tx)?, self.resolve(rx)?);
            terminals.push((format!("terminal {n}"), pads.0, pads.1));
        }
        for t in &options.transceivers {
            let pads = (self.resolve(&t.txd)?, self.resolve(&t.rxd)?, None);
            networks.entry(t.network.clone()).or_default().push(pads);
        }
        for (name, tx, rx) in terminals {
            let part = AnyPart::Terminal(Box::new(Terminal::new(baud)));
            let pins = [(Terminal::FROM_CHIP, tx), (Terminal::TO_CHIP, rx)];
            self.place(&name, part, &pins)?;
        }
        for (name, scl, sda) in eeproms {
            let pins = [(Eeprom::CLOCK, scl), (Eeprom::DATA, sda)];
            self.place(&name, AnyPart::Eeprom(Eeprom::new()), &pins)?;
        }
        for (network, transceivers) in networks {
            let standby: Vec<bool> = transceivers.iter().map(|t| t.2.is_some()).collect();
            let mut pins = Vec::new();
            for (n, (tx, rx, standby)) in transceivers.into_iter().enumerate() {
                let first = n * CanBus::PINS;
                pins.push((first + CanBus::TXD, tx));
                pins.push((first + CanBus::RXD, rx));
                pins.extend(standby.map(|pad| (first + CanBus::STANDBY, pad)));
            }
            let bus = Box::new(CanBus::new(&standby));
            self.place(&network, AnyPart::Can(bus), &pins)?;
        }
        Ok(())
    }

    fn place(&mut self, name: &str, part: AnyPart, pins: &[(usize, String)]) -> Result<(), String> {
        let slot = self.state.slots.len();
        let mut part = part;
        let mut placed = Vec::new();
        for (number, pad) in pins {
            let endpoint = self.endpoint(&format!("{name}:{number}"), pad)?;
            let now = self.now();
            let tap = self.tap(pad)?;
            tap.pins.push((slot, *number));
            let level = digital(tap.seen);
            part.get_mut().input(now, *number, level);
            placed.push(Pin {
                number: *number,
                endpoint,
                driven: Drive::Released,
            });
        }
        self.state.slots.push(Slot {
            name: name.to_owned(),
            part,
            pins: placed,
        });
        Ok(())
    }

    fn net(&self, pad: &str) -> Result<NetId, String> {
        let net = self.nets.get(pad).copied();
        net.ok_or_else(|| match (self.device.pad(pad), &self.package) {
            (Some(_), Some(package)) => format!("{pad} has no pin on {package}"),
            _ => format!("{pad} has no model"),
        })
    }

    fn endpoint(&mut self, name: &str, pad: &str) -> Result<EndpointId, String> {
        let net = self.net(pad)?;
        self.mcu.with_fabric(|fabric, now| {
            let id = fabric.nets_mut().add_endpoint(name, Some(net));
            Ok((id.map_err(|e| e.to_string())?, nothing(now)))
        })
    }

    fn tap(&mut self, pad: &str) -> Result<&mut Tap, String> {
        let net = self.net(pad)?;
        let graph = self.mcu.fabric().nets();
        let name = graph.net_name(net).unwrap_or(pad).to_owned();
        let tap = Tap {
            seen: graph.net_state(net).unwrap_or(NetState::FLOATING),
            wave: None,
            pins: Vec::new(),
        };
        Ok(self.state.taps.entry(name).or_insert(tap))
    }

    /// Changes one driver of the nets, which is created when it is first used.
    fn source(&mut self, name: &str, pad: &str, drive: Drive) -> Result<(), String> {
        let endpoint = match self.state.sources.get(name) {
            Some(endpoint) => *endpoint,
            None => {
                let endpoint = self.endpoint(name, pad)?;
                self.state.sources.insert(name.to_owned(), endpoint);
                endpoint
            }
        };
        self.change(|f, now| {
            let update = f.nets_mut().set_drive(now, endpoint, drive)?;
            f.propagate(update)
        })
    }

    fn change(
        &mut self,
        f: impl FnOnce(&mut Fabric, SimTime) -> Result<FabricUpdate, PadError>,
    ) -> Result<(), String> {
        self.mcu.with_fabric(|fabric, now| {
            let update = f(fabric, now).map_err(|e| e.to_string())?;
            Ok(((), update))
        })
    }

    pub fn definition(&self) -> Option<&'static sim_definition::Board> {
        self.definition
    }
    pub fn device(&self) -> &'static Device {
        self.device
    }
    pub fn package(&self) -> Option<&str> {
        self.package.as_deref()
    }
    pub fn mcu(&self) -> &Mcu {
        &self.mcu
    }
    pub fn mcu_mut(&mut self) -> &mut Mcu {
        &mut self.mcu
    }
    pub fn now(&self) -> SimTime {
        self.mcu.now()
    }

    /// The pad that a name stands for: a pad, an LED, a button, a connector pin or a signal of a
    /// part. A net without a pad keeps its own name, such as `ESR0`.
    pub fn resolve(&self, name: &str) -> Result<String, String> {
        if self.nets.contains_key(name) {
            return Ok(name.to_owned());
        }
        names::resolve(self.device, self.definition, name)
    }
    pub(crate) fn net_id(&self, pad: &str) -> Option<NetId> {
        self.nets.get(pad).copied()
    }
    pub(crate) fn after_reset(&self, pad: &str) -> Option<&PadConfig> {
        self.state.after_reset.get(pad)
    }
    /// The state of the net at a pad.
    pub fn net_state(&self, pad: &str) -> Option<NetState> {
        self.mcu.fabric().nets().net_state(self.net_id(pad)?)
    }
    /// The name of the net of a pad, as observers get it.
    pub fn net_name(&self, pad: &str) -> Option<&str> {
        self.mcu.fabric().nets().net_name(self.net_id(pad)?)
    }
    /// The pad of a net name that an observer gets.
    pub fn pad_of_net<'a>(&'a self, net: &'a str) -> &'a str {
        match net.split_once('.') {
            _ if self.nets.contains_key(net) => net,
            Some((_, pad)) if self.nets.contains_key(pad) => pad,
            _ => net,
        }
    }

    /// The first start, or a power-on reset.
    pub fn reset(&mut self) -> Result<(), String> {
        self.mcu.reset(ResetKind::PowerOn)?;
        let pads = self.nets.keys();
        let configs = pads.filter_map(|p| Some((p.clone(), self.mcu.pad(p)?.config)));
        self.state.after_reset = configs.collect();
        Ok(())
    }

    /// Runs the device and the parts up to a time. Actions due at `limit` are done.
    pub fn run_until(
        &mut self,
        limit: SimTime,
        observer: &mut dyn Observer,
    ) -> Result<Stop, String> {
        loop {
            if let Some(stop) = self.settle(observer)? {
                return Ok(stop);
            }
            if self.now() >= limit {
                return Ok(Stop::Limit);
            }
            let next = self.state.next_event();
            let until = next.map_or(limit, |at| at.min(limit));
            let (stop, answer) = self.slice(observer, until, |mcu, l| mcu.run_until(until, l));
            match stop {
                Stop::Limit => {}
                Stop::Requested if answer => {}
                // Something outside can wake the chip.
                Stop::Idle if until < limit && self.now() >= until => {}
                Stop::Idle => return Ok(self.settle(observer)?.unwrap_or(stop)),
                _ => return Ok(stop),
            }
        }
    }

    /// One instruction of one core. The others keep up, and so do the parts.
    pub fn step(&mut self, core: usize, observer: &mut dyn Observer) -> Result<Stop, String> {
        loop {
            if let Some(stop) = self.settle(observer)? {
                return Ok(stop);
            }
            let (stop, answer) = self.slice(observer, SimTime::MAX, |mcu, l| mcu.step(core, l));
            // The answer of a part comes before the instruction.
            if stop != Stop::Requested || !answer {
                return Ok(stop);
            }
        }
    }

    /// Returns why the device stopped, and whether only a part wanted it.
    fn slice(
        &mut self,
        user: &mut dyn Observer,
        until: SimTime,
        run: impl FnOnce(&mut Mcu, &mut Listener<'_>) -> Stop,
    ) -> (Stop, bool) {
        let mut listener = Listener {
            state: &mut self.state,
            user,
            until,
            touched: false,
            answer: false,
            user_stop: false,
        };
        let stop = run(&mut self.mcu, &mut listener);
        let answer = listener.answer && !listener.user_stop;
        (stop, answer)
    }

    /// Does everything that is due now, until no part changes a level any more. Returns a reason
    /// of the device or of the user to stop.
    ///
    /// Purpose: Bring the parts up to date with the device.
    /// Rationale: A change from outside is known to the device at once, but it reports the change
    /// in its next run. That report is the only way to the parts, so they see each level once and
    /// in order. A run up to the present time delivers it.
    fn settle(&mut self, observer: &mut dyn Observer) -> Result<Option<Stop>, String> {
        for _ in 0..MAX_ROUNDS {
            let now = self.now();
            while self.state.schedule.first().is_some_and(|s| s.0 <= now) {
                let (at, action) = self.state.schedule.remove(0);
                self.apply(&action)
                    .map_err(|e| format!("at {}: {e}", quantity::time(at)))?;
            }
            let (stop, answer) = self.slice(observer, now, |mcu, l| mcu.run_until(now, l));
            let complete = matches!(stop, Stop::Limit | Stop::Idle);
            if !complete && !answer {
                return Ok(Some(stop));
            }
            for slot in &mut self.state.slots {
                slot.part.get_mut().advance(now);
            }
            let slots = self.state.slots.iter();
            let drives: Vec<_> = slots.flat_map(Slot::changed).collect();
            if drives.is_empty() {
                if complete {
                    return Ok(None);
                }
                continue;
            }
            self.change(|f, now| {
                let update = f.nets_mut().set_drives(now, &drives)?;
                f.propagate(update)
            })?;
            self.state.slots.iter_mut().for_each(Slot::applied);
        }
        Err("the parts on the board change their levels without end".to_owned())
    }

    /// Does something at a time during a later run. Names are checked now.
    pub fn schedule(&mut self, at: SimTime, action: Action) -> Result<(), String> {
        match &action {
            Action::Press(name) | Action::Release(name) => {
                self.button(name)?;
            }
            Action::Set(name, _) | Action::Repair(name) => {
                self.net(&self.resolve(name)?)?;
            }
            Action::Fault(name, fault) => {
                self.net(&self.resolve(name)?)?;
                if let PadFault::Short(other) = fault {
                    self.net(&self.resolve(other)?)?;
                }
            }
            Action::Wire(a, b, _) => {
                self.net(&self.resolve(a)?)?;
                self.net(&self.resolve(b)?)?;
            }
            Action::Uart(_) if self.terminal().is_none() => {
                return Err("no terminal is connected".to_owned());
            }
            Action::Can(network, frame) => {
                let bus = self.can_mut(network.as_deref())?;
                bus.accepts(frame)?;
            }
            Action::Uart(_) | Action::Reset => {}
        }
        let n = self.state.schedule.partition_point(|s| s.0 <= at);
        self.state.schedule.insert(n, (at, action));
        Ok(())
    }

    /// Does something now. Levels change at once. Parts, recordings and observers see it at the
    /// beginning of the next run, which has the same time.
    pub fn apply(&mut self, action: &Action) -> Result<(), String> {
        let now = self.now();
        match action {
            Action::Press(name) => self.move_button(name, true)?,
            Action::Release(name) => self.move_button(name, false)?,
            Action::Set(name, stimulus) => self.set(name, *stimulus)?,
            Action::Fault(name, fault) => self.fault(name, fault)?,
            Action::Repair(name) => self.repair(name)?,
            Action::Wire(a, b, closed) => self.wire(a, b, *closed)?,
            Action::Uart(bytes) => {
                let terminal = self.terminal_mut().ok_or("no terminal is connected")?;
                terminal.send(now, bytes);
            }
            Action::Can(network, frame) => self.can_mut(network.as_deref())?.send(now, *frame)?,
            Action::Reset => self.reset()?,
        }
        Ok(())
    }

    fn button(&self, name: &str) -> Result<&'static sim_definition::Button, String> {
        let buttons = self.definition.map_or(&[][..], |b| &b.button);
        let found = buttons.iter().find(|b| b.name.eq_ignore_ascii_case(name));
        found.ok_or_else(|| {
            let known: Vec<&str> = buttons.iter().map(|b| b.name.as_str()).collect();
            format!("no button `{name}`; known: {}", known.join(", "))
        })
    }

    fn move_button(&mut self, name: &str, pressed: bool) -> Result<(), String> {
        let button = self.button(name)?;
        let net = button.pad.to_string();
        if !self.nets.contains_key(&net) {
            // The reset input without a model: the edge resets, and the time it is held is lost.
            return if pressed { self.reset() } else { Ok(()) };
        }
        let level = button.active == sim_definition::Level::High;
        let drive = if pressed {
            Drive::strong(level)
        } else {
            Drive::Released
        };
        self.source(&button.name, &net, drive)
    }

    fn set(&mut self, name: &str, stimulus: Stimulus) -> Result<(), String> {
        let pad = self.resolve(name)?;
        let pots = self.definition.map_or(&[][..], |b| &b.potentiometer);
        let pot = pots.iter().find(|p| p.pad.to_string() == pad);
        // Turning the potentiometer replaces its voltage. A second source would fight with it.
        let pot = pot.filter(|p| self.state.sources.contains_key(&p.name));
        let name = pot.map_or_else(|| format!("stimulus on {pad}"), |p| p.name.clone());
        self.source(&name, &pad, stimulus.drive())
    }

    /// Breaks a pad. Several faults of one pad add up.
    fn fault(&mut self, name: &str, fault: &PadFault) -> Result<(), String> {
        let pad = self.resolve(name)?;
        let net = self.net(&pad)?;
        let graph = self.mcu.fabric().nets();
        let endpoint = pin_endpoint(graph, net).ok_or_else(|| format!("{pad} has no pin"))?;
        let fault = match fault {
            PadFault::Stuck(high) => Fault::StuckEndpoint {
                endpoint,
                high: *high,
            },
            PadFault::Open => Fault::Disconnect(endpoint),
            PadFault::Weak => Fault::WeakEndpoint(endpoint),
            PadFault::Rail(high) => Fault::StuckNet { net, high: *high },
            PadFault::Short(other) => Fault::Short(net, self.net(&self.resolve(other)?)?),
        };
        let id = self
            .mcu
            .with_fabric(|fabric, now| fabric.apply_fault(now, fault).map_err(|e| e.to_string()))?;
        self.state.faults.entry(pad).or_default().push(id);
        Ok(())
    }

    fn repair(&mut self, name: &str) -> Result<(), String> {
        let pad = self.resolve(name)?;
        for id in self.state.faults.remove(&pad).unwrap_or_default() {
            self.change(|f, now| f.remove_fault(now, id))?;
        }
        Ok(())
    }

    fn wire(&mut self, a: &str, b: &str, closed: bool) -> Result<(), String> {
        let (a, b) = (self.resolve(a)?, self.resolve(b)?);
        let ends = (self.net(&a)?, self.net(&b)?);
        let name = format!("wire {} {}", (&a).min(&b), (&a).max(&b));
        let link = match self.state.wires.get(&name) {
            Some(link) => *link,
            None => {
                let link = self.mcu.with_fabric(|fabric, now| {
                    let link = fabric.nets_mut().add_link(&name, ends.0, ends.1);
                    Ok((link.map_err(|e| e.to_string())?, nothing(now)))
                })?;
                self.state.wires.insert(name, link);
                link
            }
        };
        self.change(|f, now| {
            let update = f.nets_mut().set_link(now, link, closed)?;
            f.propagate(update)
        })
    }

    /// The LEDs by what their nets show, so a pad that is no output, a short or a broken pin
    /// counts.
    pub fn leds(&self) -> Vec<LedStatus> {
        let leds = self.definition.map_or(&[][..], |b| &b.led);
        let status = |led: &sim_definition::Led| {
            let net = led.pad.to_string();
            let active_high = led.active.map(|l| l == sim_definition::Level::High);
            LedStatus {
                name: led.name.clone(),
                state: match (self.net_state(&net), active_high) {
                    (Some(net), Some(high)) => LedState::of(net, high),
                    _ => LedState::Unknown,
                },
                active_high,
                net,
            }
        };
        leds.iter().map(status).collect()
    }

    /// Records the net of a pad from now on. Returns the name of its wave, which is the pad.
    pub fn watch(&mut self, name: &str) -> Result<String, String> {
        let pad = self.resolve(name)?;
        let now = self.now();
        let next = self.state.trace.waves.len();
        let tap = self.tap(&pad)?;
        if tap.wave.is_none() {
            tap.wave = Some(next);
            let level = tap.seen.into();
            self.state.trace.waves.push(Wave::new(&pad, now, level));
        }
        Ok(pad)
    }
    pub fn trace(&self) -> &Trace {
        &self.state.trace
    }

    /// The terminal that [`Action::Uart`] types into: the last one that was added.
    pub fn terminal(&self) -> Option<&Terminal> {
        self.state.slots.iter().rev().find_map(|s| match &s.part {
            AnyPart::Terminal(t) => Some(t.as_ref()),
            _ => None,
        })
    }
    fn terminal_mut(&mut self) -> Option<&mut Terminal> {
        let mut slots = self.state.slots.iter_mut().rev();
        slots.find_map(|s| match &mut s.part {
            AnyPart::Terminal(t) => Some(t.as_mut()),
            _ => None,
        })
    }
    fn buses(&self) -> impl Iterator<Item = (&str, &CanBus)> {
        self.state.slots.iter().filter_map(|s| match &s.part {
            AnyPart::Can(bus) => Some((s.name.as_str(), bus.as_ref())),
            _ => None,
        })
    }
    /// The names of all CAN buses.
    pub fn can_networks(&self) -> Vec<&str> {
        self.buses().map(|(name, _)| name).collect()
    }
    /// A CAN bus by its name.
    pub fn can_network(&self, name: &str) -> Option<&CanBus> {
        self.buses().find(|(n, _)| *n == name).map(|(_, bus)| bus)
    }
    /// The network that is meant when none is named: `CAN`, or the first one without it.
    pub fn default_network(&self) -> Option<&str> {
        let names = self.can_networks();
        let usual = names.iter().find(|n| **n == CAN_NETWORK);
        usual.or(names.first()).copied()
    }
    /// The bus of the default network.
    pub fn can(&self) -> Option<&CanBus> {
        self.can_network(self.default_network()?)
    }
    /// A bus by its name, or that of the default network.
    fn can_mut(&mut self, name: Option<&str>) -> Result<&mut CanBus, String> {
        let name = name.or(self.default_network()).map(str::to_owned);
        let known = self.can_networks().join(", ");
        let found = self.state.slots.iter_mut().find_map(|s| match &mut s.part {
            AnyPart::Can(bus) if name.as_ref() == Some(&s.name) => Some(bus.as_mut()),
            _ => None,
        });
        found.ok_or_else(|| match name {
            Some(name) if !known.is_empty() => {
                format!("no CAN network `{name}`; known: {known}")
            }
            _ => "no CAN bus is connected".to_owned(),
        })
    }

    /// Puts a node for the outside on a network, or on the default one. It acknowledges frames unless it
    /// is silent.
    pub fn join_can(&mut self, network: Option<&str>, node: CanNode) -> Result<(), String> {
        let now = self.now();
        let joined = self.can_mut(network)?.join(now, node);
        joined.map_err(|e| format!("the CAN network {e}"))
    }

    /// Connects an SPI device. Pads in the order select, clock, data to and from the device.
    pub fn add_spi(
        &mut self,
        name: &str,
        pads: [&str; 4],
        format: SpiFormat,
        answers: &[u32],
    ) -> Result<(), String> {
        let numbers = [
            SpiDevice::SELECT,
            SpiDevice::CLOCK,
            SpiDevice::INPUT,
            SpiDevice::OUTPUT,
        ];
        let mut pins = Vec::new();
        for (number, pad) in numbers.into_iter().zip(pads) {
            pins.push((number, self.resolve(pad)?));
        }
        // Earlier changes that wait for the next run do not concern this device.
        self.settle(&mut Silent)?;
        let mut device = SpiDevice::new(format);
        device.answer(answers);
        self.place(name, AnyPart::Spi(device), &pins)
    }
    pub fn spi(&self, name: &str) -> Option<&SpiDevice> {
        self.state.slots.iter().find_map(|s| match &s.part {
            AnyPart::Spi(device) if s.name == name => Some(device),
            _ => None,
        })
    }

    /// An EEPROM by the name that the board gives it.
    pub fn eeprom(&self, name: &str) -> Option<&Eeprom> {
        self.state.slots.iter().find_map(|s| match &s.part {
            AnyPart::Eeprom(eeprom) if s.name == name => Some(eeprom),
            _ => None,
        })
    }

    /// Everything that changes during a run. [`Board::restore`] needs a board that was built with
    /// the same options and firmware.
    pub fn save(&self) -> Result<Vec<u8>, String> {
        let all = (self.mcu.save()?, &self.state);
        postcard::to_stdvec(&all).map_err(|e| e.to_string())
    }
    pub fn restore(&mut self, saved: &[u8]) -> Result<(), String> {
        let read = postcard::from_bytes::<(Vec<u8>, State)>(saved);
        let (mcu, state) = read.map_err(|e| format!("no saved board: {e}"))?;
        self.mcu.restore(&mcu)?;
        self.state = state;
        Ok(())
    }
}

/// An update that changes nothing, for additions to the graph.
fn nothing(time: SimTime) -> FabricUpdate {
    FabricUpdate {
        time,
        changes: Vec::new(),
        reports: Vec::new(),
        pads: Vec::new(),
    }
}

/// The endpoint of the chip on the net of a pad.
fn pin_endpoint(graph: &NetGraph, net: NetId) -> Option<EndpointId> {
    let name = graph.net_name(net)?;
    graph.endpoint_id(&format!("{name}:pad"))
}

/// The nets of the bonded pads. The fabric puts the name of the device before that of the pad.
fn pad_nets(mcu: &Mcu) -> BTreeMap<String, NetId> {
    let graph = mcu.fabric().nets();
    let pad = |id: NetId| {
        let name = graph.net_name(id)?;
        let mut pads = [Some(name), name.split_once('.').map(|n| n.1)].into_iter();
        let pad = pads.find_map(|n| n.filter(|n| mcu.pad(n).is_some()))?;
        Some((pad.to_owned(), id))
    };
    graph.nets().filter_map(pad).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_led_needs_level_and_current() {
        let net = |drive| sim_nets::resolve([drive]);
        for (state, active, want) in [
            (net(Drive::strong(false)), false, LedState::On),
            (net(Drive::strong(true)), false, LedState::Off),
            (net(Drive::weak(false)), false, LedState::Off),
            (net(Drive::resistor(true)), true, LedState::On),
            (net(Drive::Released), false, LedState::Off),
        ] {
            assert_eq!(LedState::of(state, active), want, "{state:?}");
        }
        let fight = sim_nets::resolve([Drive::strong(false), Drive::strong(true)]);
        assert_eq!(LedState::of(fight, false), LedState::Unknown);
    }
}
