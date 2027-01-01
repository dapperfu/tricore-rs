//! The interrupt registers that every GTM channel has: NOTIFY, EN, FORCINT and MODE.
use serde::{Deserialize, Serialize};

/// Reference: iLLD `IfxGtm_IrqMode`. The details of the modes are from knowledge of the GTM
/// specification; the family manual is not available locally.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Irq {
    notify: u8,
    enable: u8,
    mode: u8,
}

const LEVEL: u8 = 0;
const PULSE: u8 = 1;
const PULSE_NOTIFY: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrqReg {
    Notify,
    Enable,
    Force,
    Mode,
}

impl Irq {
    /// The flags to report in level mode.
    pub fn level(&self) -> bool {
        self.mode == LEVEL && self.notify & self.enable != 0
    }
    /// Whether an enabled flag is set, as the interrupt concentrator shows it.
    pub fn pending(&self) -> bool {
        self.notify & self.enable != 0
    }
    /// Sets flags. The result is true if that makes a pulse.
    pub fn raise(&mut self, events: u8) -> bool {
        let hit = events & self.enable != 0;
        let busy = self.pending();
        self.notify |= match self.mode {
            PULSE => events & !self.enable,
            _ => events,
        };
        hit && match self.mode {
            LEVEL => false,
            PULSE | PULSE_NOTIFY => true,
            _ => !busy,
        }
    }
    pub fn read(&self, reg: IrqReg) -> u32 {
        u32::from(match reg {
            IrqReg::Notify => self.notify,
            IrqReg::Enable => self.enable,
            IrqReg::Force => 0,
            IrqReg::Mode => self.mode,
        })
    }
    /// `flags` are the flags that the channel has. The result is as for `raise`.
    pub fn write(&mut self, reg: IrqReg, data: u32, flags: u8, force_open: bool) -> bool {
        let data = data as u8;
        match reg {
            IrqReg::Notify => self.notify &= !data,
            IrqReg::Enable => self.enable = data & flags,
            IrqReg::Mode => self.mode = data & 3,
            IrqReg::Force if force_open => return self.raise(data & flags),
            IrqReg::Force => {}
        }
        false
    }
}
