//! The registers that the bus interface of every AURIX module has: clock control, kernel
//! reset, access enable and suspend control.
use crate::regs::{Fault, Guard, Lanes, bit};
use serde::{Deserialize, Serialize};
use sim_periph::Ctx;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelReg {
    Clc,
    ResetClear,
    Reset1,
    Reset0,
    Access1,
    Access0,
    Suspend,
}

/// What the module must do after a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelAction {
    None,
    ClockGate,
    Reset,
}

/// The access enable registers are stored but not enforced, because a requester is known by
/// its CPU and not by its master tag.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kernel {
    clc: u32,
    reset0: u32,
    reset1: u32,
    access: [u32; 2],
    suspend: u32,
}

impl Default for Kernel {
    fn default() -> Self {
        Kernel {
            clc: 0b11,
            reset0: 0,
            reset1: 0,
            access: [u32::MAX, 0],
            suspend: 0,
        }
    }
}

const DISR: u32 = 1;
const DISS: u32 = 2;
const EDIS: u32 = 8;
const RSTSTAT: u32 = 2;
/// OCS: SUS with its write protection SUS_P, and the trigger set fields.
const SUS: u32 = 0x0F00_0000;
const SUS_P: u32 = 28;
const SUSSTA: u32 = 1 << 29;

impl Kernel {
    pub fn clocked(&self) -> bool {
        self.clc & DISS == 0
    }
    pub fn read(&self, reg: KernelReg) -> u32 {
        match reg {
            KernelReg::Clc => self.clc,
            KernelReg::ResetClear => 0,
            KernelReg::Reset1 => self.reset1,
            KernelReg::Reset0 => self.reset0,
            KernelReg::Access1 => self.access[1],
            KernelReg::Access0 => self.access[0],
            KernelReg::Suspend => self.suspend,
        }
    }
    pub fn write(
        &mut self,
        reg: KernelReg,
        lanes: Lanes,
        ctx: &Ctx,
    ) -> Result<KernelAction, Fault> {
        match reg {
            KernelReg::Access0 | KernelReg::Access1 => Guard::Safety.check(ctx)?,
            KernelReg::Suspend => Guard::Open.check(ctx)?,
            _ => Guard::Endinit.check(ctx)?,
        }
        match reg {
            KernelReg::Clc => {
                let v = lanes.merge(self.clc, DISR | EDIS);
                self.clc = v & !DISS | if v & DISR != 0 { DISS } else { 0 };
                return Ok(KernelAction::ClockGate);
            }
            KernelReg::ResetClear => {
                if bit(lanes.data, 0) {
                    self.reset0 &= !RSTSTAT;
                }
            }
            KernelReg::Reset1 => self.reset1 = lanes.merge(self.reset1, 1),
            KernelReg::Reset0 => self.reset0 = lanes.merge(self.reset0, 1),
            KernelReg::Access1 => {}
            KernelReg::Access0 => self.access[0] = lanes.merge(self.access[0], u32::MAX),
            KernelReg::Suspend => {
                if bit(lanes.data, SUS_P) {
                    self.suspend = lanes.merge(self.suspend, SUS);
                }
                self.suspend &= !SUSSTA;
            }
        }
        if self.reset0 & self.reset1 & 1 != 0 {
            self.reset0 = RSTSTAT;
            self.reset1 = 0;
            return Ok(KernelAction::Reset);
        }
        Ok(KernelAction::None)
    }
}
