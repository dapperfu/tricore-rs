//! Die temperature sensor of the PMS: DTSSTAT and DTSLIM.
use crate::bits::{Fault, Guard, Lanes, extract, field, flag};
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_periph::{
    Capability, CapabilityStatus, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError, Token,
};
use tricore_memory::{Access, BusError, Width};

/// Offsets from DTSSTAT, which is at PMS + 1C0H.
pub const DTSSTAT: u32 = 0;
pub const DTSLIM: u32 = 8;
/// Port `TEMP`: the junction temperature in millionths of a degree Celsius, in place of
/// microvolts.
pub const TEMPERATURE: Port = Port(0);
/// Service request `DTS`, SRC_PMSDTS.
pub const MEASURED: IrqLine = IrqLine(0);

const MEASUREMENT: Token = Token(0);
/// tM of the data sheet, upper limit, in picoseconds.
const PERIOD: u64 = 2_700_000_000;
/// LOWER, LLU, UPPER and UOF.
const LIMITS: u32 = 0x8FFF_8FFF;
const LOCK: u32 = 30;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    /// Millionths of a degree Celsius.
    temperature: i64,
    result: u32,
    limits: u32,
}

/// The sensor measures all the time and requests service after each measurement.
///
/// Purpose: Give iLLD Dts code a temperature that a test can change, and its interrupt.
/// Rationale: DTSSTAT and DTSLIM lie inside the PMS. This model covers only their window, so a
/// device can route PMS + 1C0H to 1CBH here instead of to the PMS model.
/// Assumptions: RESULT inverts the conversion in iLLD IfxDts_Dts: `7.505 * (T + 273.15)`. Each
/// measurement takes the maximum of the data sheet. LLU and UOF stay until software writes 0. The
/// limit register has its full range after reset.
/// Constraints: SLCK is unsupported, because no local source tells what it locks.
/// Requirements: None
/// Plans: 79@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD IfxDts_Dts.c, IfxPms_regdef.h
/// Reference: TC37x Data Sheet V1.1, table 3-25
pub struct Dts {
    ambient: i64,
    state: State,
}

/// The 12-bit result for a temperature in millionths of a degree Celsius.
fn code(temperature: i64) -> u32 {
    let kelvin = i128::from(temperature) + 273_150_000;
    (kelvin * 7505 / 1_000_000_000).clamp(0, 0xFFF) as u32
}

impl Dts {
    /// `ambient` holds while nothing drives `TEMP`, in millionths of a degree Celsius.
    pub fn new(ambient: i64) -> Self {
        Dts {
            ambient,
            state: State {
                temperature: ambient,
                result: 0,
                limits: 0x0FFF_0000,
            },
        }
    }
    fn measure_again(now: SimTime, ctx: &mut Ctx) {
        if let Ok(at) = now.after(PERIOD) {
            ctx.schedule(at, MEASUREMENT);
        }
    }
    fn word(&self, offset: u32) -> Option<u32> {
        match offset & !3 {
            DTSSTAT => Some(self.state.result),
            DTSLIM => Some(self.state.limits),
            _ => None,
        }
    }
    fn write_limits(&mut self, w: Lanes, ctx: &Ctx) -> Result<(), Fault> {
        Guard::Supervisor.check(ctx)?;
        if w.strobe(LOCK) {
            return Err(Fault::Unsupported("PMS_DTSLIM.SLCK"));
        }
        // The flags can only be cleared.
        let flags = self.state.limits & 0x8000_8000;
        let new = w.merge(self.state.limits, LIMITS);
        self.state.limits = new & (0x0FFF_0FFF | flags);
        Ok(())
    }
}

impl Peripheral for Dts {
    fn port(&self, name: &str) -> Option<Port> {
        (name == "TEMP").then_some(TEMPERATURE)
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        (name == "DTS").then_some(MEASURED)
    }
    /// A warm reset does not restart the measurement.
    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        if kind == ResetKind::PowerOn {
            self.state = State {
                temperature: self.state.temperature,
                ..Dts::new(self.ambient).state
            };
            Self::measure_again(ctx.now(), ctx);
        }
    }
    fn read(&mut self, offset: u32, width: Width, _ctx: &mut Ctx) -> Result<u32, BusError> {
        self.peek(offset, width)
            .ok_or_else(|| Fault::Denied.at(offset, width, Access::Read))
    }
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        Lanes::new(offset, width, data)
            .filter(|_| offset & !3 == DTSLIM)
            .ok_or(Fault::Denied)
            .and_then(|w| self.write_limits(w, ctx))
            .map_err(|fault| fault.at(offset, width, Access::Write))
    }
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        extract(offset, width, self.word(offset)?)
    }
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }
    fn event(&mut self, _token: Token, ctx: &mut Ctx) {
        let s = &mut self.state;
        s.result = code(s.temperature);
        let below = s.result < field(s.limits, 0, 12);
        let above = s.result > field(s.limits, 16, 12);
        s.limits |= flag(below, 15) | flag(above, 31);
        ctx.service(MEASURED);
        Self::measure_again(ctx.now(), ctx);
    }
    fn analog_input(&mut self, port: Port, level: Option<i64>, _ctx: &mut Ctx) {
        if port == TEMPERATURE {
            self.state.temperature = level.unwrap_or(self.ambient);
        }
    }
    fn capabilities(&self) -> Vec<Capability> {
        vec![Capability {
            feature: "PMS die temperature sensor".into(),
            status: CapabilityStatus::Partial,
            note: "iLLD IfxDts_Dts.c and data sheet table 3-25. Function of SLCK, and how LLU and UOF \
                   are cleared, have no local source"
                .into(),
        }]
    }
    fn save(&self) -> Vec<u8> {
        // Plain data in memory cannot fail to encode. An empty state is refused by `load`.
        postcard::to_stdvec(&self.state).unwrap_or_default()
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        self.state = postcard::from_bytes(state).map_err(|e| StateError(e.to_string()))?;
        Ok(())
    }
}
