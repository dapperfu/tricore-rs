//! Converter control block CONVCTRL, which sets the phase synchronization of the converters.
use crate::bits::{Fault, Guard, Lanes, bit, extract, field, flag};
use serde::{Deserialize, Serialize};
use sim_periph::{
    Capability, CapabilityStatus, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError,
};
use tricore_memory::{Access, BusError, Width};

const CLC: u32 = 0x00;
const ID: u32 = 0x08;
const OCS: u32 = 0x28;
const KRSTCLR: u32 = 0x2C;
const KRST1: u32 = 0x30;
const KRST0: u32 = 0x34;
const ACCEN0: u32 = 0x3C;
const CCCTRL: u32 = 0x7C;
const PHSCFG: u32 = 0x80;
const PHSSFTY: u32 = 0x84;

/// CCCTRL.TC value that opens the configuration, from IfxConvctrl_enableConfigurationAccess.
const UNLOCKED: u32 = 0xB;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    clc: u32,
    ocs: u32,
    accen: u32,
    /// KRST1.RST in bit 0 and KRST0.RST in bit 1.
    reset_requests: u32,
    reset_done: bool,
    ccctrl: u32,
    phscfg: u32,
    frozen: bool,
}

const RESET: State = State {
    clc: 1,
    ocs: 0,
    accen: u32::MAX,
    reset_requests: 0,
    reset_done: false,
    ccctrl: 0,
    phscfg: 0,
    frozen: false,
};

/// The CONVCTRL registers.
///
/// Purpose: Let software set up the converter clocks as the iLLD and the EVADC examples do.
/// Rationale: The only function is the PHSYNC signal at a fraction of the peripheral clock. The
/// converter model does not align to it, so the divider is stored and has no effect.
/// Assumptions: A write to a locked PHSCFG, and an access to CCCTRL, PHSCFG or PHSSFTY with the
/// module disabled, is a bus error. Reset values are 0 except CLC and ACCEN0.
/// Constraints: Fault injection is unsupported, so the alarm CC_ALARM never occurs.
/// Requirements: None
/// Plans: 79@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD IfxConverter_regdef.h, IfxConverter_reg.h and IfxConvctrl.h
/// Reference: TC37x User's Manual appendix, chapter CONVCTRL
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Convctrl {
    state: State,
}

impl Default for Convctrl {
    fn default() -> Self {
        Self::new()
    }
}

impl Convctrl {
    pub fn new() -> Self {
        Convctrl { state: RESET }
    }
    fn word(&self, offset: u32) -> Result<u32, Fault> {
        let s = &self.state;
        let disabled = bit(s.clc, 0);
        Ok(match offset & !3 {
            CLC => s.clc | flag(disabled, 1),
            ID => {
                return Err(Fault::Unsupported(
                    "CONVCTRL_ID: value not in a local source",
                ));
            }
            OCS => s.ocs | flag(s.frozen && field(s.ocs, 24, 4) != 0, 29),
            KRSTCLR => 0,
            KRST1 => s.reset_requests & 1,
            KRST0 => s.reset_requests >> 1 | flag(s.reset_done, 1),
            ACCEN0 => s.accen,
            CCCTRL..=PHSSFTY if disabled => return Err(Fault::Denied),
            CCCTRL => s.ccctrl,
            PHSCFG => s.phscfg,
            PHSSFTY => 0,
            _ => return Err(Fault::Denied),
        })
    }
    fn guard(offset: u32) -> Guard {
        match offset & !3 {
            CLC | KRSTCLR | KRST1 | KRST0 | CCCTRL => Guard::Endinit,
            ACCEN0 => Guard::Safety,
            _ => Guard::Supervisor,
        }
    }
    fn write_word(&mut self, offset: u32, w: Lanes, ctx: &Ctx) -> Result<(), Fault> {
        // Also refuses absent registers and those of the disabled module.
        self.word(offset)?;
        Self::guard(offset).check(ctx)?;
        let master = u32::from(ctx.requester().master.0);
        let allowed = master < 32 && bit(self.state.accen, master);
        if matches!(offset & !3, CCCTRL..=PHSSFTY) && !allowed {
            return Err(Fault::Denied);
        }
        let s = &mut self.state;
        match offset & !3 {
            CLC => s.clc = w.merge(s.clc, 9),
            OCS => s.ocs = w.merge_if(s.ocs, 0x0F00_0000, 28),
            KRSTCLR => s.reset_done &= !w.strobe(0),
            reset @ (KRST0 | KRST1) => {
                let n = u32::from(reset == KRST0);
                let request = w.merge(s.reset_requests >> n, 1) & 1;
                s.reset_requests = s.reset_requests & !(1 << n) | request << n;
                if s.reset_requests == 3 {
                    self.restart(ResetKind::Module);
                    self.state.reset_done = true;
                }
            }
            ACCEN0 => s.accen = w.merge(s.accen, u32::MAX),
            CCCTRL => s.ccctrl = w.merge(s.ccctrl, 0xF000_0000),
            PHSCFG => {
                if field(s.ccctrl, 28, 4) != UNLOCKED {
                    return Err(Fault::Denied);
                }
                s.phscfg = w.merge_if(s.phscfg, 0xF, 15);
            }
            _ => {
                // FIPD and FICN inject a fault with 0 in the first and 1 in the second bit. ALFCLR
                // has nothing to clear.
                let inject = |n| !w.strobe(n) && w.strobe(n + 16);
                if inject(4) || inject(5) {
                    return Err(Fault::Unsupported("CONVCTRL_PHSSFTY: fault injection"));
                }
            }
        }
        Ok(())
    }
    fn restart(&mut self, kind: ResetKind) {
        let s = &self.state;
        let frozen = s.frozen;
        self.state = match kind {
            ResetKind::Module => State {
                clc: s.clc,
                ocs: s.ocs,
                accen: s.accen,
                frozen,
                ..RESET
            },
            _ => State { frozen, ..RESET },
        };
    }
}

impl Peripheral for Convctrl {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, _name: &str) -> Option<IrqLine> {
        None
    }
    fn reset(&mut self, kind: ResetKind, _ctx: &mut Ctx) {
        self.restart(kind);
    }
    fn read(&mut self, offset: u32, width: Width, _ctx: &mut Ctx) -> Result<u32, BusError> {
        self.word(offset)
            .and_then(|word| extract(offset, width, word).ok_or(Fault::Denied))
            .map_err(|fault| fault.at(offset, width, Access::Read))
    }
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        Lanes::new(offset, width, data)
            .ok_or(Fault::Denied)
            .and_then(|w| self.write_word(offset, w, ctx))
            .map_err(|fault| fault.at(offset, width, Access::Write))
    }
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        extract(offset, width, self.word(offset).ok()?)
    }
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }
    fn freeze(&mut self, frozen: bool, _ctx: &mut Ctx) {
        self.state.frozen = frozen;
    }
    fn capabilities(&self) -> Vec<Capability> {
        [
            (
                "CONVCTRL registers",
                CapabilityStatus::Partial,
                "CLC, KRST, OCS, ACCEN0, and PHSCFG behind CCCTRL.TC and PDWC, as in the iLLD. Reset values, \
                 and that a locked or disabled register gives a bus error, have no local source. \
                 CONVCTRL_ID is unsupported, its value has no local source",
            ),
            (
                "CONVCTRL phase synchronizer",
                CapabilityStatus::Partial,
                "PHSDIV is stored. Conversions are not aligned to PHSYNC",
            ),
            (
                "CONVCTRL safety logic",
                CapabilityStatus::Unsupported,
                "Fault injection in PHSSFTY. ALF stays 0 and CC_ALARM, SMU alarm ALM11[12], never occurs",
            ),
            (
                "CONVCTRL sleep mode",
                CapabilityStatus::Unsupported,
                "CLC.EDIS is stored without effect",
            ),
        ]
        .map(|(feature, status, note)| Capability {
            feature: feature.into(),
            status,
            note: note.into(),
        })
        .into()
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
