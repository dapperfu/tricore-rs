use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime};
use sim_nets::{Drive, Logic};
use sim_pads::PadConfig;
use tricore_memory::{BusError, MasterId, Width};

/// A signal port of a model, such as channel 0 output A. Each model documents its numbering
/// with named constants. Device definitions map ports to pad mux inputs and outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Port(pub u16);

/// An interrupt output of a model. The device definition maps it to an SRC register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct IrqLine(pub u16);

/// A clock of the clock control unit. The system model produces it, the other models use it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Clock {
    Osc,
    Back,
    Source0,
    Source1,
    Source2,
    Sri,
    Cpu(u8),
    Spb,
    Bbb,
    Fsi,
    Fsi2,
    Stm,
    Gtm,
    Can,
    AsclinFast,
    AsclinSlow,
    Qspi,
    Adc,
    Msc,
    I2c,
    Hspdm,
    Reference1,
    Reference2,
    Eray,
    Geth,
}

/// Who makes an access, and what the ENDINIT protection allows at this moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requester {
    /// CPU number for a core, or a DMA resource partition.
    pub master: MasterId,
    pub supervisor: bool,
    /// ENDINIT of the accessing CPU is clear, or the global ENDINIT (EICON0) is.
    pub endinit_open: bool,
    /// Safety ENDINIT is clear.
    pub safety_open: bool,
}

impl Requester {
    /// A supervisor access of CPU0 with all protection open, for tests.
    pub const OPEN: Self = Requester {
        master: MasterId(0),
        supervisor: true,
        endinit_open: true,
        safety_open: true,
    };
}

/// Names one pending timed event of a model. Scheduling a token again replaces it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct Token(pub u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResetKind {
    /// Cold or warm power-on.
    PowerOn,
    System,
    Application,
    /// KRST0 and KRST1 of one module.
    Module,
}

/// What a model asks its surroundings to do. The device applies effects in order after the call
/// returns, so models can be tested without a device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    /// Call `event(token)` at an absolute time.
    Schedule {
        at: SimTime,
        token: Token,
    },
    Cancel {
        token: Token,
    },
    /// Change this model's drive on one of its output ports.
    Output {
        port: Port,
        drive: Drive,
    },
    /// A service request pulse. The interrupt router sets SRR of the mapped SRC register.
    Service {
        line: IrqLine,
    },
    /// A port module changed the configuration of one of its pads.
    ConfigurePad {
        pin: u8,
        config: PadConfig,
    },
    /// A watchdog opened or closed an ENDINIT protection. `None` is the safety ENDINIT.
    Endinit {
        cpu: Option<u8>,
        open: bool,
    },
    /// The system model starts or stops a CPU, or sets its start address.
    CpuControl {
        cpu: u8,
        halted: bool,
        start: Option<u32>,
    },
    /// The interrupt router presents a new highest pending priority to a CPU. Zero is none.
    Pending {
        cpu: u8,
        priority: u8,
    },
    /// Bus master read or write. The result arrives through `bus_complete`.
    BusRead {
        id: u32,
        addr: u32,
        width: Width,
    },
    BusWrite {
        id: u32,
        addr: u32,
        width: Width,
        data: u64,
    },
    /// A named internal signal to other models, such as a trigger or a fault. Device
    /// definitions route it to `trigger` of the receivers.
    Trigger {
        source: u16,
        level: bool,
    },
    /// Ask the device to reset.
    RequestReset {
        kind: ResetKind,
        reason: String,
    },
    /// New output frequency of a clock generator. `None` stops the clock.
    ClockOutput {
        clock: Clock,
        rate: Option<Rate>,
    },
    /// A frame-level message, in the encoding of the model's bus module.
    Frame {
        channel: u16,
        bytes: Vec<u8>,
    },
    /// Behavior that is not modeled and matters now. The device stops with this diagnostic.
    Unsupported {
        what: String,
    },
}

/// Call context: the current time and the effects collected so far.
#[derive(Debug)]
pub struct Ctx {
    now: SimTime,
    requester: Requester,
    effects: Vec<Effect>,
}

impl Ctx {
    /// For calls that are no register access, and for tests.
    pub fn new(now: SimTime) -> Self {
        Self::with_requester(now, Requester::OPEN)
    }
    pub fn with_requester(now: SimTime, requester: Requester) -> Self {
        Self::with_buffer(now, requester, Vec::new())
    }
    /// Collects the effects in an empty list that was used before, to save its allocation.
    ///
    /// Plans: 35@plans/20270101_161436_faster-pins-and-wires.md
    pub fn with_buffer(now: SimTime, requester: Requester, effects: Vec<Effect>) -> Self {
        debug_assert!(effects.is_empty());
        Ctx {
            now,
            requester,
            effects,
        }
    }
    pub fn now(&self) -> SimTime {
        self.now
    }
    pub fn requester(&self) -> Requester {
        self.requester
    }
    pub fn push(&mut self, effect: Effect) {
        self.effects.push(effect);
    }
    pub fn schedule(&mut self, at: SimTime, token: Token) {
        self.push(Effect::Schedule { at, token });
    }
    pub fn cancel(&mut self, token: Token) {
        self.push(Effect::Cancel { token });
    }
    pub fn output(&mut self, port: Port, drive: Drive) {
        self.push(Effect::Output { port, drive });
    }
    pub fn service(&mut self, line: IrqLine) {
        self.push(Effect::Service { line });
    }
    pub fn unsupported(&mut self, what: impl Into<String>) {
        self.push(Effect::Unsupported { what: what.into() });
    }
    pub fn effects(&self) -> &[Effect] {
        &self.effects
    }
    pub fn into_effects(self) -> Vec<Effect> {
        self.effects
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CapabilityStatus {
    Modeled,
    Partial,
    Unsupported,
    NotApplicable,
}

/// One entry of the capability manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capability {
    pub feature: String,
    pub status: CapabilityStatus,
    /// Manual and section, or the reason for a limitation.
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateError(pub String);

impl std::fmt::Display for StateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "peripheral state cannot be restored: {}", self.0)
    }
}
impl std::error::Error for StateError {}

/// A memory-mapped peripheral model.
///
/// Offsets are relative to the instance base. Register data is right-aligned. A register or
/// field that exists on hardware but is not modeled returns `BusErrorKind::Unsupported`; an
/// offset with no register returns what the manual specifies, normally `Denied`.
pub trait Peripheral: Send {
    /// Resolves the name of a signal of this module, as in the iLLD pin map symbols: `TX`,
    /// `RXA`, `TXD01`, `SLSO3`, `TOUT12`. Inputs with alternatives keep their letter, because
    /// the module itself selects between them.
    fn port(&self, name: &str) -> Option<Port>;
    /// Resolves the name of a service request, as in the SRC register names without the
    /// module: `TX`, `RX`, `ERR`, `SR0`, `INT3`.
    fn irq_line(&self, name: &str) -> Option<IrqLine>;
    /// The clocks this model needs. The device calls `clock_changed` for each before the
    /// first access and on every change.
    fn clocks(&self) -> Vec<Clock> {
        Vec::new()
    }
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx);
    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError>;
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError>;
    /// Reads a register without side effects.
    fn peek(&self, offset: u32, width: Width) -> Option<u32>;
    /// Whether the read just made would give the same value and leave the same state each time,
    /// until something other than the passing of time reaches this model.
    ///
    /// Purpose: Let a loop that polls a status register be skipped up to the next event.
    /// Rationale: Only the model knows which reads clear a flag, take from a queue, or show a counter.
    /// Constraints: Without an answer from the model, each read is executed.
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        false
    }

    fn event(&mut self, _token: Token, _ctx: &mut Ctx) {}
    fn clock_changed(&mut self, _clock: Clock, _rate: Option<Rate>, _ctx: &mut Ctx) {}
    /// A digital input port changed.
    fn input(&mut self, _port: Port, _level: Logic, _ctx: &mut Ctx) {}
    /// An analog input port changed, in microvolts. `None` means undriven.
    fn analog_input(&mut self, _port: Port, _microvolts: Option<i64>, _ctx: &mut Ctx) {}
    /// An internal signal routed from another model's `Effect::Trigger`.
    fn trigger(&mut self, _sink: u16, _level: bool, _ctx: &mut Ctx) {}
    fn bus_complete(&mut self, _id: u32, _result: Result<u64, BusError>, _ctx: &mut Ctx) {}
    fn frame(&mut self, _channel: u16, _bytes: &[u8], _ctx: &mut Ctx) {}
    /// The device entered or left debug freeze.
    fn freeze(&mut self, _frozen: bool, _ctx: &mut Ctx) {}

    fn capabilities(&self) -> Vec<Capability>;
    /// Complete mutable state, postcard-encoded.
    fn save(&self) -> Vec<u8>;
    fn load(&mut self, state: &[u8]) -> Result<(), StateError>;
}
