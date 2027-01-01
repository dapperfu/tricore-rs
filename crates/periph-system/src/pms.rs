//! Power management system: supply monitors, regulator configuration and the standby monitor.
//! The supplies are always good. Standby is not modeled.
use crate::Device;
use crate::regs::Class::{Application as App, PowerOn as Cold};
use crate::regs::Guard::{Any, Safety};
use crate::regs::{self, File, Reg, cap};
use crate::scu::table::ROOM_TEMPERATURE;
use serde::{Deserialize, Serialize};
use sim_periph::{
    Capability, CapabilityStatus, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError, Token,
};
use tricore_memory::{Access, BusError, Width};

const EVRSTAT: u32 = 0x02C;
const AG_STDBY0: u32 = 0x188;
const MONBISTSTAT: u32 = 0x190;
const MONBISTCTRL: u32 = 0x198;
const CMD_STDBY: u32 = 0x19C;
const AGFSP_STDBY0: u32 = 0x1A4;

/// Self test of the monitors. No local source for the duration.
const BIST_PS: u64 = 10_000_000;
const BIST: Token = Token(0);
/// Measurement time of the die temperature sensor, the maximum of the data sheet.
/// Reference: TC37x data sheet, table 3-25, tM
const DTS_PS: u64 = 2_700_000_000;
const DTS: Token = Token(1);
/// Service request at the end of each measurement.
const DTS_LINE: IrqLine = IrqLine(0);
/// TSTOK and TSTDONE
const BIST_PASSED: u32 = 1 | 1 << 3;
const BIST_RUNS: u32 = 1 << 2;
/// Writes to the standby monitor need this bit, else they have no effect.
const BITPROT: u32 = 1 << 30;

/// Conversion results for VDD 1.25 V, VDDP3 3.3 V and VEXT 5 V, from the formulas of iLLD
/// `IfxPmsEvr_getAdcVddResult`, `getAdcVddp3Result` and `getAdcVextResult`.
const PRIMARY_ADC: u32 = 108 | 158 << 8 | 198 << 16;
/// The same for the secondary monitor, `IfxPmsEvr_setSecondaryOverVoltageThresholdMv`.
const SECONDARY_ADC: u32 = 217 | 221 << 8 | 217 << 16;
/// VDDPD 1.25 V, VEVRSB 5 V and VDDM 5 V
const SECONDARY_ADC2: u32 = 217 | 217 << 8 | 217 << 16;

/// Offsets and access: TC37x User's Manual V2.0.0, table 52. Masks: iLLD `IfxPms_regdef.h`. The
/// reset values are in the family manual, which is not available locally. They are zero here.
#[rustfmt::skip]
const COMMON: &[Reg] = &[
    Reg::absent("ID", 0x008),
    Reg::ro("EVRADCSTAT", 0x034, PRIMARY_ADC, Cold),
    store("EVRRSTCON", 0x03C, 0x55FF_FFFF),
    Reg::ro("EVRRSTSTAT", 0x044, 0, Cold),
    store("EVRTRIM", 0x04C, 0x7F3F_FFFF),
    Reg::ro("EVRTRIMSTAT", 0x050, 0, Cold),
    Reg::ro("MONSTAT1", 0x060, SECONDARY_ADC, Cold),
    Reg::ro("MONSTAT2", 0x064, SECONDARY_ADC2, Cold),
    store("MONCTRL", 0x068, 0x40FF_FFFF),
    store("MONFILT", 0x070, 0x60FF_FFFF),
    store("PMSIEN", 0x074, 0x3FEF_0FFF),
    store("UVMON", 0x078, 0x40FF_FFFF),
    store("OVMON", 0x07C, 0x40FF_FFFF),
    store("UVMON2", 0x080, 0x7FFF_FFFF),
    store("OVMON2", 0x084, 0x40FF_FFFF),
    store("HSMUVMON", 0x088, 0xFFFF_FFFF),
    store("HSMOVMON", 0x08C, 0x87FF_FFFF),
    store("EVR33CON", 0x090, 0x40FF_30FF),
    store("EVROSCCTRL", 0x0A0, 0xA03F_003F),
    store("PMSWCR0", 0x0B4, 0xFFF7_FFFC),
    store("PMSWCR2", 0x0B8, 0x00FF_0000),
    // WUTEN starts the wake-up timer.
    store("PMSWCR3", 0x0C0, 0x60FF_FFFF).traps(1 << 27),
    // SCREN starts the standby controller.
    store("PMSWCR4", 0x0C4, 0x00FF_0060).traps(1 << 25),
    store("PMSWCR5", 0x0C8, 0x0000_0054),
    Reg::ro("PMSWSTAT", 0x0D4, 0, Cold),
    Reg::ro("PMSWSTAT2", 0x0D8, 0, Cold),
    Reg::ro("PMSWUTCNT", 0x0DC, 0, Cold),
    store("PMSWSTATCLR", 0x0E8, 0),
    Reg::ro("EVRSDSTAT0", 0x0FC, 0, Cold),
    // UP and LCK read zero: an update is complete at once.
    store("EVRSDCTRL0", 0x108, 0x3FFF_FFFF),
    store("EVRSDCTRL1", 0x10C, 0x4FFF_FFFF),
    store("EVRSDCTRL2", 0x110, 0x4FFF_0FFF),
    store("EVRSDCTRL3", 0x114, 0x0FFF_FFFF),
    store("EVRSDCTRL4", 0x118, 0x0FFF_003F),
    store("EVRSDCTRL5", 0x11C, 0x0FFF_FFFF),
    store("EVRSDCTRL6", 0x120, 0x0077_FFFF),
    store("EVRSDCTRL7", 0x124, 0x07FF_03FF),
    store("EVRSDCTRL8", 0x128, 0x1333_3FFF),
    store("EVRSDCTRL9", 0x12C, 0x0000_07FF),
    store("EVRSDCTRL10", 0x130, 0x3000_FFFF),
    store("EVRSDCOEFF0", 0x148, 0x7FFF_FFFF),
    store("EVRSDCOEFF1", 0x14C, 0x7FFF_FFFF),
    store("EVRSDCOEFF2", 0x150, 0x3FFF_FFFF),
    store("EVRSDCOEFF3", 0x154, 0xFFFF_FFFF),
    store("AG_STDBY0", AG_STDBY0, 0),
    store("AG_STDBY1", AG_STDBY0 + 4, 0),
    Reg::ro("MONBISTSTAT", MONBISTSTAT, 0, Cold),
    store("MONBISTCTRL", MONBISTCTRL, 0),
    store("CMD_STDBY", CMD_STDBY, 0xF),
    store("AGFSP_STDBY0", AGFSP_STDBY0, 0x0000_FFF0),
    store("AGFSP_STDBY1", AGFSP_STDBY0 + 4, 0x0001_FFBF),
    Reg::ro("DTSSTAT", 0x1C0, ROOM_TEMPERATURE, Cold),
    Reg::new("DTSLIM", 0x1C8, 0, 0x4FFF_0FFF, Any, Cold),
    Reg::new("OTSS", 0x1E0, 0, 0x0000_0F0F, Any, Cold),
    Reg::new("OTSC0", 0x1E4, 0, 0x0F0F_0F0F, Any, Cold),
    Reg::new("OTSC1", 0x1E8, 0, 0xFFFF_0F0F, Any, Cold),
];
#[rustfmt::skip]
const FULL_EVRC: &[Reg] = &[
    store("EVRSDCTRL11", 0x134, 0x371F_1F1F),
    store("EVRSDCOEFF4", 0x158, 0x3FFF_FFFF),
    store("EVRSDCOEFF5", 0x15C, 0xFFFF_FFFF),
    store("EVRSDCOEFF6", 0x160, 0x00FF_FFFF),
    store("EVRSDCOEFF7", 0x164, 0x0000_FFFF),
    store("EVRSDCOEFF8", 0x168, 0x00FF_FFFF),
    store("EVRSDCOEFF9", 0x16C, 0x0000_FFFF),
];

const fn store(name: &'static str, off: u32, w: u32) -> Reg {
    Reg::new(name, off, 0, w, Safety, Cold)
}

fn registers(d: &Device) -> Vec<Reg> {
    let mut regs = COMMON.to_vec();
    if d.has_full_evrc {
        regs.extend_from_slice(FULL_EVRC);
    }
    let (enable1, enable0) = if d.has_full_evrc {
        (0x1F8, 0x1FC)
    } else {
        (0x1FC, 0x1F8)
    };
    regs.extend([
        Reg::ro("EVRSTAT", EVRSTAT, d.evr_status, Cold),
        Reg::new("ACCEN1", enable1, 0, 0, Safety, App).word(),
        Reg::new("ACCEN0", enable0, u32::MAX, u32::MAX, Safety, App).word(),
    ]);
    regs
}

/// Power management system.
pub struct Pms {
    file: File,
}

#[derive(Serialize, Deserialize)]
struct State(Vec<u32>);

impl Pms {
    pub fn new(device: &Device) -> Self {
        Pms {
            file: File::new("PMS", registers(device)),
        }
    }

    fn start_measurement(ctx: &mut Ctx) {
        if let Ok(at) = ctx.now().after(DTS_PS) {
            ctx.schedule(at, DTS);
        }
    }
}

impl Peripheral for Pms {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    /// No other event occurs: the supplies are good, and standby is not modeled.
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        (name == "DTS").then_some(DTS_LINE)
    }

    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        self.file.reset(kind);
        if kind == ResetKind::PowerOn {
            ctx.cancel(BIST);
            // A warm reset does not restart the measurement.
            Self::start_measurement(ctx);
        }
    }

    fn read(&mut self, offset: u32, width: Width, _ctx: &mut Ctx) -> Result<u32, BusError> {
        let (reg, shift) = self.file.locate(offset, width, Access::Read)?;
        Ok(regs::part(self.file.get(reg.off), shift, width))
    }

    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        let who = ctx.requester();
        let w = self.file.check_write(offset, width, data, who, |_| false)?;
        let protected = w.data & BITPROT == 0;
        match w.reg.off {
            CMD_STDBY | MONBISTCTRL | AGFSP_STDBY0..=0x1A8 if protected => {}
            MONBISTCTRL => {
                if w.data & 2 != 0 {
                    self.file.put(MONBISTSTAT, 0);
                    ctx.cancel(BIST);
                }
                if w.data & 1 != 0 {
                    self.file.put(MONBISTSTAT, BIST_RUNS);
                    if let Ok(at) = ctx.now().after(BIST_PS) {
                        ctx.schedule(at, BIST);
                    }
                }
            }
            off => self.file.put(off, w.merged),
        }
        Ok(())
    }

    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        let (reg, shift) = self.file.locate(offset, width, Access::Read).ok()?;
        Some(regs::part(self.file.get(reg.off), shift, width))
    }
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }

    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        match token {
            BIST => self.file.put(MONBISTSTAT, BIST_PASSED),
            DTS => {
                ctx.service(DTS_LINE);
                Self::start_measurement(ctx);
            }
            _ => {}
        }
    }

    fn capabilities(&self) -> Vec<Capability> {
        vec![
            cap(
                "PMS supplies and regulators",
                CapabilityStatus::Partial,
                "Registers store their bits. Supplies read as 1.25 V, 3.3 V and 5 V. Reset values are zero: family manual not available locally.",
            ),
            cap(
                "PMS monitor self test",
                CapabilityStatus::Partial,
                "Always passes. Duration not verified. ID unsupported.",
            ),
            cap(
                "PMS die temperature",
                CapabilityStatus::Partial,
                "Constant 25 degrees Celsius. A measurement ends every 2.7 ms, the maximum of the data sheet, and requests service. The limits have no effect.",
            ),
            cap(
                "PMS standby",
                CapabilityStatus::Unsupported,
                "Standby entry, wake-up timer and standby controller.",
            ),
        ]
    }

    fn save(&self) -> Vec<u8> {
        regs::save(&State(self.file.values().to_vec()))
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        let State(values) = regs::load(state)?;
        self.file.restore(values)
    }
}
