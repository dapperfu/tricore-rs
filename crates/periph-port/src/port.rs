use crate::decode::{
    LPCR_RX_CONTROL, LPCR_TX_CONTROL, SELECT_CONTROLLER, disabled, lvds, pad_config, pulled,
};
use crate::def::{Controller, LvdsKind, PortDef};
use crate::map::Reg;
use serde::{Deserialize, Serialize};
use sim_nets::{Drive, Logic};
use sim_pads::{DriverMode, Lvds, PadConfig, Pull};
use sim_periph::{
    Capability, CapabilityStatus, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind, StateError,
};
use tricore_memory::{Access, BusError, BusErrorKind, Width};

/// Numbers of the internal signals that [`Peripheral::trigger`] takes.
pub mod sink {
    /// The emergency stop signal of the SCU, active high.
    pub const EMERGENCY_STOP: u16 = 0;
    /// Pads default to tri-state: PMSWCR5.TRISTREQ, or HWCFG6 low at power-on. Set it before the
    /// reset, because the IOCR registers take it over there.
    pub const TRISTATE: u16 = 1;
    /// The SMU drives its fault signaling pin. It counts while PCSR.SEL of that pin is set.
    pub const SMU_OUTPUT: u16 = 2;
    /// Plus the pin number: the EVADC switches on the pull-down or the pull-up of a pin for a
    /// diagnosis. It counts while PCSR.SEL of that pin is set.
    pub const EVADC_PULL_DOWN: u16 = 0x10;
    pub const EVADC_PULL_UP: u16 = 0x20;
}

/// PC and PDR fields after the startup software ran.
const RESET_PULL_UP: u32 = 0x10;
const RESET_PDR: u32 = 0x2222_2222;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    out: u16,
    iocr: [u32; 4],
    pdr: [u32; 2],
    esr: u16,
    pdisc: u16,
    pcsr: u16,
    lpcr: Vec<u32>,
    accen0: u32,
    /// Last defined level of each pin.
    levels: u16,
    stop: bool,
    tristate: bool,
    smu_output: bool,
    pull_down: u16,
    pull_up: u16,
    /// What the pads were last told.
    applied: Vec<PadConfig>,
}

/// One port module, P00 to P41.
///
/// `Port(pin)` is the GPIO data output and the pad level input of a pin. The configuration of the
/// pad goes out as [`Effect::ConfigurePad`]: `select` is 0 for GPIO, 1 to 7 for ALT1 to ALT7, and
/// [`SELECT_CONTROLLER`] while another module drives the pin.
///
/// Purpose: Be the only owner of the pads, so that a signal reaches the board only as the firmware
/// configured it, and so that IN shows the pin and not the OUT latch.
/// Assumptions: The registers start as the startup software leaves them, because the emulator
/// enters the ELF file directly.
/// Requirements: None
/// Plans: 73@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: AURIX TC37x User's Manual V2.0.0, chapter 14
pub struct PortModule {
    def: PortDef,
    state: State,
}

fn bit(pin: u8) -> u16 {
    1 << (pin & 15)
}

impl PortModule {
    /// The module as after a reset with pull-ups selected. [`Peripheral::reset`] tells the pads.
    pub fn new(def: PortDef) -> Self {
        let state = Self::reset_state(&def, false);
        PortModule { def, state }
    }

    pub fn def(&self) -> &PortDef {
        &self.def
    }

    fn reset_state(def: &PortDef, tristate: bool) -> State {
        let mut iocr = [0; 4];
        let mut pdr = [0; 2];
        for pin in 0..16u8 {
            let (group, shift) = (usize::from(pin / 4), u32::from(pin % 4) * 8);
            let pull = def.pins & !def.no_reset_pull & bit(pin) != 0 && !tristate;
            if pull {
                iocr[group] |= RESET_PULL_UP << shift;
            }
        }
        for (half, value) in pdr.iter_mut().enumerate() {
            // The startup software skips a register when the package has none of its pins.
            if !def.analog && def.bonded >> (8 * half) & 0xFF != 0 {
                *value = RESET_PDR & nibbles(def.pins, half);
            }
        }
        let lpcr = |kind| match kind {
            LvdsKind::Transmit => 0x5480,
            // LRXTERM comes from the trimming of each chip and stays 0 here.
            LvdsKind::Receive => 0xC0,
            LvdsKind::Supply => 0x80,
        };
        State {
            out: 0,
            iocr,
            pdr,
            esr: 0,
            pdisc: if def.analog {
                def.pins
            } else {
                def.pins & !def.bonded
            },
            pcsr: def.controlled_by(Controller::Smu),
            lpcr: def.lvds.iter().map(|l| lpcr(l.kind)).collect(),
            accen0: u32::MAX,
            levels: 0,
            stop: false,
            tristate,
            smu_output: false,
            pull_down: 0,
            pull_up: 0,
            applied: vec![PadConfig::default(); 16],
        }
    }

    fn pins(&self) -> impl Iterator<Item = u8> + use<> {
        let pins = self.def.pins;
        (0..16u8).filter(move |p| pins & bit(*p) != 0)
    }

    /// Purpose: Combine all registers and overriding signals into the configuration of one pad.
    ///
    /// PDISC is last, because it turns everything digital off. Emergency stop replaces the whole
    /// IOCR setting, except on a pin that transmits LVDS.
    /// Requirements: None
    /// Plans: 73@plans/20270101_013114_tricore-emulator-parallel-build.md
    /// Reference: AURIX TC37x User's Manual V2.0.0, 14.3, Exceptions for Emergency Stop
    /// Implementation, and registers Pn_ESR, Pn_PDISC, Pn_PCSR
    fn configured(&self, pin: u8) -> PadConfig {
        let s = &self.state;
        let mask = bit(pin);
        let pc = s.iocr[usize::from(pin / 4)] >> (u32::from(pin % 4) * 8 + 3) & 0x1F;
        let pdr = s.pdr[usize::from(pin / 8)] >> (u32::from(pin % 8) * 4) & 0xF;
        let mut config = pad_config(pc as u8, pdr as u8);
        if s.pdisc & mask != 0 {
            return disabled(config);
        }
        config.output_enable &= self.def.input_only & mask == 0;
        for (control, value) in self.def.lvds.iter().zip(&s.lpcr) {
            if control.pins.0 == pin || control.pins.1 == pin {
                config.lvds = lvds(control.kind, *value);
            }
        }
        // RX_EN disables the CMOS path, although IOCR has to select an output for LVDS.
        config.output_enable &= !matches!(config.lvds, Lvds::Receive { .. });
        let transmits = matches!(config.lvds, Lvds::Transmit { .. });
        let stoppable = s.esr & !self.def.stop_exempt & mask != 0;
        if s.stop && stoppable && !transmits {
            let pull = !s.tristate && self.def.no_reset_pull & mask == 0;
            let pc = if pull { 2 } else { 0 };
            config = PadConfig {
                lvds: config.lvds,
                ..pad_config(pc, pdr as u8)
            };
        }
        let selected = s.pcsr & mask;
        if s.smu_output && selected & self.def.controlled_by(Controller::Smu) != 0 {
            config = PadConfig {
                select: SELECT_CONTROLLER,
                output_enable: true,
                mode: DriverMode::PushPull,
                pull_enable: false,
                ..config
            };
        }
        if selected & self.def.controlled_by(Controller::Evadc) != 0 && !config.output_enable {
            if s.pull_down & mask != 0 {
                config = pulled(config, Pull::Down);
            } else if s.pull_up & mask != 0 {
                config = pulled(config, Pull::Up);
            }
        }
        config
    }

    /// Tells the pads what changed, or everything.
    fn apply(&mut self, all: bool, ctx: &mut Ctx) {
        for pin in self.pins() {
            let config = self.configured(pin);
            let applied = &mut self.state.applied[usize::from(pin)];
            if all || *applied != config {
                *applied = config;
                ctx.push(Effect::ConfigurePad { pin, config });
            }
        }
    }

    fn set_out(&mut self, value: u16, all: bool, ctx: &mut Ctx) {
        let value = value & self.def.pins;
        let changed = if all {
            self.def.pins
        } else {
            value ^ self.state.out
        };
        self.state.out = value;
        for pin in self.pins().filter(|p| changed & bit(*p) != 0) {
            let drive = Drive::strong(value & bit(pin) != 0);
            ctx.output(Port(pin.into()), drive);
        }
    }

    fn value(&self, reg: Reg) -> u32 {
        let s = &self.state;
        match reg {
            Reg::Out => s.out.into(),
            Reg::Omr | Reg::Omsr(_) | Reg::Omcr(_) | Reg::Accen1 => 0,
            Reg::Id => 0x00C8_C000 | u32::from(self.def.revision),
            Reg::Iocr(n) => s.iocr[n],
            // The disabled Schmitt trigger has no documented level. Zero is an assumption.
            Reg::In => (s.levels & !s.pdisc).into(),
            Reg::Pdr(n) => s.pdr[n],
            Reg::Esr => s.esr.into(),
            Reg::Pdisc => s.pdisc.into(),
            Reg::Pcsr => s.pcsr.into(),
            Reg::Lpcr(n) => s.lpcr[n],
            Reg::Accen0 => s.accen0,
        }
    }

    /// Stores a full register value. Bits without a function are dropped.
    fn store(&mut self, reg: Reg, value: u32, ctx: &mut Ctx) {
        let pins = self.def.pins;
        let low = value as u16;
        let high = (value >> 16) as u16;
        match reg {
            Reg::Out => self.set_out(low, false, ctx),
            // Set and clear together toggle.
            Reg::Omr => {
                let out = self.state.out;
                self.set_out(out & !high | low & !out, false, ctx);
            }
            Reg::Omsr(group) => self.set_out(self.state.out | low & group, false, ctx),
            Reg::Omcr(group) => self.set_out(self.state.out & !(high & group), false, ctx),
            Reg::Iocr(n) => {
                let fields = (0..4).filter(|i| pins >> (4 * n + i) & 1 != 0);
                let mask = fields.fold(0u32, |m, i| m | 0xF8 << (8 * i));
                self.state.iocr[n] = value & mask;
            }
            Reg::Pdr(n) => self.state.pdr[n] = value & nibbles(pins, n),
            Reg::Esr => self.state.esr = low & self.def.stop_bits,
            Reg::Pdisc => self.state.pdisc = low & pins,
            Reg::Pcsr => self.store_pcsr(low & self.def.select_bits(), ctx),
            Reg::Lpcr(n) => self.store_lpcr(n, value, ctx),
            Reg::Accen0 => self.state.accen0 = value,
            Reg::Accen1 | Reg::Id | Reg::In => {}
        }
        self.apply(false, ctx);
    }

    fn store_pcsr(&mut self, value: u16, ctx: &mut Ctx) {
        let set = value & !self.state.pcsr;
        self.state.pcsr = value;
        for who in [Controller::Ethernet, Controller::Scr] {
            let pins = set & self.def.controlled_by(who);
            if pins != 0 {
                let port = self.def.number;
                ctx.unsupported(format!(
                    "P{port:02}_PCSR gives pins 0x{pins:04X} to the {who:?} module, which is not modeled"
                ));
            }
        }
    }

    fn store_lpcr(&mut self, n: usize, value: u32, ctx: &mut Ctx) {
        let control = self.def.lvds[n];
        let (mask, hsct) = match control.kind {
            LvdsKind::Receive => (0x00FF, LPCR_RX_CONTROL),
            LvdsKind::Transmit => (0xFF80, LPCR_TX_CONTROL),
            LvdsKind::Supply => (0x0080, 0),
        };
        let was = std::mem::replace(&mut self.state.lpcr[n], value & mask);
        if value & !was & hsct != 0 {
            let (port, x) = (self.def.number, control.index);
            ctx.unsupported(format!(
                "P{port:02}_LPCR{x} gives the LVDS pads to the HSCT module, which is not modeled"
            ));
        }
    }
}

/// The PDR bits of the implemented pins in one half of the port.
fn nibbles(pins: u16, half: usize) -> u32 {
    (0..8)
        .filter(|i| pins >> (8 * half + i) & 1 != 0)
        .fold(0, |m, i| m | 0xF << (4 * i))
}

fn lanes(offset: u32, width: Width) -> Option<(u32, u32)> {
    let fits = width != Width::Double && offset.is_multiple_of(width.bytes());
    let shift = (offset & 3) * 8;
    fits.then(|| (shift, width.mask() as u32))
}

fn denied(addr: u32, width: Width, access: Access) -> BusError {
    BusError {
        addr,
        access,
        width,
        kind: BusErrorKind::Denied,
    }
}

impl Peripheral for PortModule {
    /// The pin number in decimal, `0` to `15`.
    fn port(&self, name: &str) -> Option<Port> {
        let pin = self.pins().find(|p| p.to_string() == name)?;
        Some(Port(pin.into()))
    }
    fn irq_line(&self, _name: &str) -> Option<IrqLine> {
        None
    }

    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        // A port has no KRST registers.
        if kind == ResetKind::Module {
            return;
        }
        // Levels and signals from outside last through a reset.
        let old = self.state.clone();
        self.state = State {
            levels: old.levels,
            stop: old.stop,
            smu_output: old.smu_output,
            pull_down: old.pull_down,
            pull_up: old.pull_up,
            ..Self::reset_state(&self.def, old.tristate)
        };
        self.apply(true, ctx);
        self.set_out(0, true, ctx);
    }

    fn read(&mut self, offset: u32, width: Width, _ctx: &mut Ctx) -> Result<u32, BusError> {
        self.peek(offset, width)
            .ok_or_else(|| denied(offset, width, Access::Read))
    }

    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        let refuse = || denied(offset, width, Access::Write);
        let (shift, mask) = lanes(offset, width).ok_or_else(refuse)?;
        let reg = Reg::at(&self.def, offset & !3).ok_or_else(refuse)?;
        if !reg.writable(ctx.requester(), self.state.accen0) {
            return Err(refuse());
        }
        // The modification registers read as 0, so a narrow write is padded with zeros there.
        let old = self.value(reg) & !(mask << shift);
        self.store(reg, old | (data & mask) << shift, ctx);
        Ok(())
    }

    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        let (shift, mask) = lanes(offset, width)?;
        let reg = Reg::at(&self.def, offset & !3)?;
        Some(self.value(reg) >> shift & mask)
    }

    /// No read has a side effect, and only inputs and writes change a value.
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }

    /// A floating or contended pin keeps its last bit in IN, as a Schmitt trigger does. The pad
    /// fabric reports the undefined level.
    fn input(&mut self, port: Port, level: Logic, _ctx: &mut Ctx) {
        let pin = self.pins().find(|p| Port(u16::from(*p)) == port);
        if let (Some(pin), Some(high)) = (pin, level.known()) {
            self.state.levels = set(self.state.levels, pin, high);
        }
    }

    fn trigger(&mut self, sink: u16, level: bool, ctx: &mut Ctx) {
        let s = &mut self.state;
        match sink {
            sink::EMERGENCY_STOP => s.stop = level,
            sink::TRISTATE => s.tristate = level,
            sink::SMU_OUTPUT => s.smu_output = level,
            0x10..0x20 => s.pull_down = set(s.pull_down, (sink & 15) as u8, level),
            0x20..0x30 => s.pull_up = set(s.pull_up, (sink & 15) as u8, level),
            _ => return,
        }
        self.apply(false, ctx);
    }

    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::{Modeled, Partial, Unsupported};
        let number = self.def.number;
        let entry = |feature: &str, status, note: &str| Capability {
            feature: format!("P{number:02} {feature}"),
            status,
            note: note.into(),
        };
        let mut list = vec![
            entry(
                "OUT, OMR, OMSRx, OMCRx, IOCRx, PDRx, ESR, PDISC, ACCENx",
                Modeled,
                "User's Manual chapter 14. Values after reset are those after the startup software",
            ),
            entry(
                "IN",
                Partial,
                "Level of the pad. An undefined level keeps the last bit, and a pin disabled by \
                 PDISC reads 0: both are assumptions, no local manual states them",
            ),
            entry(
                "PDRx.PDx",
                Partial,
                "Driver strength and edge are reported by the pad. Edges have no duration",
            ),
            entry(
                "ID.MODREV",
                Partial,
                "Reads 1. The manual leaves the revision open",
            ),
        ];
        if !self.def.lvds.is_empty() {
            list.push(entry(
                "LPCRx",
                Partial,
                "LVDS levels and direction. HSCT control is unsupported, and tuning, trimming and \
                 termination have no effect",
            ));
        }
        for (who, _) in &self.def.controllers {
            let (status, note) = match who {
                Controller::Evadc => (Modeled, "Pulls follow the diagnosis signals of the EVADC"),
                Controller::Smu => (
                    Partial,
                    "The pin follows the SMU output signal as push-pull",
                ),
                Controller::Scr => (Unsupported, "No standby controller model"),
                Controller::Ethernet => (Unsupported, "No Ethernet model"),
            };
            list.push(entry(&format!("PCSR for {who:?}"), status, note));
        }
        list
    }

    fn save(&self) -> Vec<u8> {
        postcard::to_stdvec(&self.state).unwrap_or_default()
    }
    fn load(&mut self, bytes: &[u8]) -> Result<(), StateError> {
        let state: State = postcard::from_bytes(bytes).map_err(|e| StateError(e.to_string()))?;
        if state.lpcr.len() != self.def.lvds.len() || state.applied.len() != 16 {
            return Err(StateError(format!(
                "not a state of port {:02}",
                self.def.number
            )));
        }
        self.state = state;
        Ok(())
    }
}

fn set(mask: u16, pin: u8, on: bool) -> u16 {
    if on {
        mask | bit(pin)
    } else {
        mask & !bit(pin)
    }
}
