//! Debug system control CBS (Cerberus), as far as software without a debugger uses it.
use crate::regs::{self, Class, File, Guard, Reg, cap};
use serde::{Deserialize, Serialize};
use sim_periph::{
    Capability, CapabilityStatus, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError,
};
use tricore_memory::{Access, BusError, Width};

const SIZE: u32 = 0x200;
const OEC: u32 = 0x78;
const OCNTRL: u32 = 0x7C;
const OSTATE: u32 = 0x80;

/// OSTATE.OEN: the debug system is enabled.
const OEN: u32 = 1 << 0;
/// OSTATE.WDTSUS: a halt by the debugger also stops the watchdogs.
const WDTSUS: u32 = 1 << 7;
/// Writes to OEC.PAT, one after the other, that enable the debug system.
const PATTERN: [u32; 4] = [0xA1, 0x5E, 0xA1, 0x5E];
const DISABLE: u32 = 1 << 8;
const OCNTRL_WDTSUS_P: u32 = 1 << 12;
const OCNTRL_WDTSUS: u32 = 1 << 13;

#[derive(Serialize, Deserialize)]
struct State {
    values: Vec<u32>,
    matched: u8,
}

/// The CBS registers OEC, OCNTRL and OSTATE.
///
/// Purpose: Let drivers ask whether a debugger has enabled the debug system, and enable it
/// themselves, as IfxStm_enableOcdsSuspend and IfxScuWdt_enableWatchdogWithDebugger of iLLD do.
/// Assumptions: After power-on no tool is connected, so OSTATE reads 0. Its other status bits
/// are not known from a local source. A wrong pattern starts the sequence again. Only a power-on
/// reset clears the state, and a write needs supervisor mode.
/// Constraints: All other registers, and control bits without a model, are unsupported.
/// Requirements: None
/// Plans: 39@plans/20270101_023010_examples-gcc-socketcan-dbc.md
/// Reference: iLLD IfxCbs_regdef.h, IfxStm.c and IfxScuWdt.c
#[derive(Clone, Debug)]
pub struct Cbs {
    file: File,
    /// How many writes of the enabling pattern have arrived.
    matched: u8,
}

impl Default for Cbs {
    fn default() -> Self {
        Self::new()
    }
}

impl Cbs {
    pub fn new() -> Self {
        let register = |off| match off {
            OEC => Reg::new("OEC", off, 0, 0, Guard::Supervisor, Class::PowerOn)
                .traps(!(0xFF | DISABLE)),
            OCNTRL => Reg::new("OCNTRL", off, 0, 0, Guard::Supervisor, Class::PowerOn)
                .traps(!(OCNTRL_WDTSUS_P | OCNTRL_WDTSUS)),
            OSTATE => Reg::ro("OSTATE", off, 0, Class::PowerOn),
            _ => Reg::absent("this CBS register", off),
        };
        Cbs {
            file: File::new("CBS", (0..SIZE).step_by(4).map(register).collect()),
            matched: 0,
        }
    }

    fn pattern(&mut self, byte: u32) {
        let expected = PATTERN.get(usize::from(self.matched));
        self.matched = match expected {
            Some(&e) if e == byte => self.matched + 1,
            _ => u8::from(byte == PATTERN[0]),
        };
        if usize::from(self.matched) == PATTERN.len() {
            self.file.set_bits(OSTATE, OEN, OEN);
            self.matched = 0;
        }
    }
}

impl Peripheral for Cbs {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, _name: &str) -> Option<IrqLine> {
        None
    }
    fn reset(&mut self, kind: ResetKind, _ctx: &mut Ctx) {
        self.file.reset(kind);
        if kind == ResetKind::PowerOn {
            self.matched = 0;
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
        match w.reg.off {
            OEC => {
                if offset == OEC {
                    self.pattern(w.data & 0xFF);
                }
                if w.data & DISABLE != 0 {
                    self.file.set_bits(OSTATE, OEN, 0);
                }
            }
            OCNTRL if w.data & OCNTRL_WDTSUS_P != 0 => {
                let on = if w.data & OCNTRL_WDTSUS != 0 {
                    WDTSUS
                } else {
                    0
                };
                self.file.set_bits(OSTATE, WDTSUS, on);
            }
            _ => {}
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
    fn capabilities(&self) -> Vec<Capability> {
        vec![
            cap(
                "CBS debug enable",
                CapabilityStatus::Partial,
                "OSTATE.OEN and WDTSUS only. No debugger counts as connected, also not GDB. WDTSUS has no effect of its own, because a halt by GDB stops all time.",
            ),
            cap(
                "CBS trigger lines, trace and tool interface",
                CapabilityStatus::Unsupported,
                "Every other CBS register.",
            ),
        ]
    }
    fn save(&self) -> Vec<u8> {
        regs::save(&State {
            values: self.file.values().to_vec(),
            matched: self.matched,
        })
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        let State { values, matched } = regs::load(state)?;
        self.file.restore(values)?;
        self.matched = matched;
        Ok(())
    }
}
