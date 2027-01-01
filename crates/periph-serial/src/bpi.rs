//! Bus interface registers that ASCLIN, QSPI and I2C share: clock control, kernel reset, access
//! enable and debug suspend.

use crate::regs::{Fault, merge, unsupported};
use serde::{Deserialize, Serialize};
use sim_periph::Requester;

const CLC: u32 = 0x00;
const ID: u32 = 0x08;
const OCS: u32 = 0xE8;
const KRSTCLR: u32 = 0xEC;
const KRST1: u32 = 0xF0;
const KRST0: u32 = 0xF4;
const ACCEN1: u32 = 0xF8;
const ACCEN0: u32 = 0xFC;

const DISR: u32 = 1;
const DISS: u32 = 1 << 1;
const EDIS: u32 = 1 << 3;
const RST: u32 = 1;
const RSTSTAT: u32 = 1 << 1;

/// What the kernel has to do after a write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Done,
    /// CLC enabled or disabled the kernel clock.
    Clock,
    Reset,
}

/// The reset values and the ENDINIT protection come from the iLLD sequences and from the
/// author's knowledge: the family manual is not available locally.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Bpi {
    clc: u32,
    krst0: u32,
    krst1: u32,
    accen0: u32,
}

impl Default for Bpi {
    fn default() -> Self {
        Bpi {
            clc: DISR | DISS,
            krst0: 0,
            krst1: 0,
            accen0: u32::MAX,
        }
    }
}

impl Bpi {
    pub fn enabled(&self) -> bool {
        self.clc & DISS == 0
    }
    /// The kernel reset sets its status and leaves the other bus interface registers.
    pub fn kernel_reset(&mut self) {
        self.krst0 = RSTSTAT;
        self.krst1 = 0;
    }
    /// Whether ACCEN0 lets this master write. It does not limit reads.
    pub fn admits(&self, who: Requester) -> bool {
        let bit = 1u32.checked_shl(u32::from(who.master.0)).unwrap_or(0);
        self.accen0 & bit != 0
    }
    /// `None` when the offset is no bus interface register.
    pub fn read(&self, word: u32) -> Option<Result<u32, Fault>> {
        Some(Ok(match word {
            CLC => self.clc,
            ID => return Some(unsupported("module identification: value not known")),
            // Suspend control works only while a debugger enables OCDS.
            OCS | KRSTCLR | ACCEN1 => 0,
            KRST1 => self.krst1,
            KRST0 => self.krst0,
            ACCEN0 => self.accen0,
            _ => return None,
        }))
    }
    pub fn write(
        &mut self,
        word: u32,
        value: u32,
        mask: u32,
        who: Requester,
    ) -> Option<Result<Outcome, Fault>> {
        let open = match word {
            CLC | KRSTCLR | KRST1 | KRST0 => who.endinit_open && self.admits(who),
            ACCEN0 | ACCEN1 => who.safety_open,
            OCS => self.admits(who),
            ID => false,
            _ => return None,
        };
        if !who.supervisor || !open {
            return Some(Err(Fault::Denied));
        }
        let mut outcome = Outcome::Done;
        match word {
            CLC => {
                let new = merge(self.clc, value, mask) & (DISR | EDIS);
                self.clc = new | (new & DISR) << 1;
                outcome = Outcome::Clock;
            }
            KRSTCLR if value & 1 != 0 => self.krst0 &= !RSTSTAT,
            KRST1 => self.krst1 = merge(self.krst1, value, mask) & RST,
            KRST0 => self.krst0 = (self.krst0 & RSTSTAT) | merge(self.krst0, value, mask) & RST,
            ACCEN0 => self.accen0 = merge(self.accen0, value, mask),
            _ => {}
        }
        if self.krst0 & self.krst1 & RST != 0 {
            outcome = Outcome::Reset;
        }
        Some(Ok(outcome))
    }
}
