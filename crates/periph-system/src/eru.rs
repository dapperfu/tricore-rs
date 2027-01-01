//! External request unit: edge detection on eight channels, pattern detection and gating on
//! eight outputs.
//!
//! The family manual is not available locally. The registers follow their bit descriptions in the
//! iLLD and the driver `IfxScuEru`; outputs 4 to 7 share the service requests of outputs 0 to 3,
//! as the iLLD examples assume (`outputChannel % 4`).
use crate::regs::{File, Write, field};
use crate::scu::offset::{EICR0, EIFR, FMR, IGCR0, PDRR};
use crate::signal::{self, scu_source};
use serde::{Deserialize, Serialize};
use sim_periph::{Ctx, IrqLine};

/// Levels of the inputs: bit `8 * channel + input`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Inputs(u64);

/// The half of a register that belongs to a channel. Two channels share each register.
fn half(f: &File, first: u32, n: u32) -> u32 {
    f.get(first + 4 * (n / 2)) >> (16 * (n % 2))
}

impl Inputs {
    pub fn input(&mut self, index: u16, high: bool, f: &mut File, ctx: &mut Ctx) {
        let bit = 1u64.checked_shl(index.into()).unwrap_or(0);
        let was = self.0 & bit != 0;
        self.0 = if high { self.0 | bit } else { self.0 & !bit };
        let channel = u32::from(index) / 8;
        let c = half(f, EICR0, channel);
        if was == high || field(c, 4, 3) != u32::from(index) % 8 {
            return;
        }
        let (falling, rising) = (c & 1 << 8 != 0, c & 1 << 9 != 0);
        let level_detection = c & 1 << 10 != 0;
        let flag = 1 << channel;
        if if high { rising } else { falling } {
            set_flags(f.get(EIFR) | flag, f, ctx);
            if c & 1 << 11 != 0 {
                fire(field(c, 12, 3), f, ctx);
            }
        } else if level_detection {
            set_flags(f.get(EIFR) & !flag, f, ctx);
        }
    }
}

/// Handles a write to FMR or IGCR. Returns false when the register belongs elsewhere.
pub(crate) fn write(w: &Write, f: &mut File, ctx: &mut Ctx) -> bool {
    match w.reg.off {
        FMR => {
            let flags = (f.get(EIFR) | field(w.data, 0, 8)) & !field(w.data, 16, 8);
            set_flags(flags, f, ctx);
        }
        off if (IGCR0..IGCR0 + 16).contains(&off) => {
            f.put(off, w.merged);
            set_flags(f.get(EIFR), f, ctx);
        }
        _ => return false,
    }
    true
}

/// Sets the request flags and updates the patterns that depend on them.
fn set_flags(flags: u32, f: &mut File, ctx: &mut Ctx) {
    f.put(EIFR, flags);
    let old = f.get(PDRR);
    let pattern = |n: &u32| {
        let wanted = field(half(f, IGCR0, *n), 0, 8);
        wanted != 0 && flags & wanted == wanted
    };
    let new = (0..8).filter(pattern).fold(0, |bits, n| bits | 1 << n);
    f.put(PDRR, new);
    for n in (0..8).filter(|n| (old ^ new) & 1 << n != 0) {
        signal::level(scu_source::ERU_PDOUT + n as u16, new & 1 << n != 0, ctx);
        if half(f, IGCR0, n) & 1 << 13 != 0 {
            fire(n, f, ctx);
        }
    }
}

/// A trigger reaches output `n` and passes when its gate is open.
fn fire(n: u32, f: &File, ctx: &mut Ctx) {
    let matched = f.get(PDRR) & 1 << n != 0;
    let open = match field(half(f, IGCR0, n), 14, 2) {
        0 => false,
        1 => true,
        2 => matched,
        _ => !matched,
    };
    if open {
        ctx.service(IrqLine((n % 4) as u16));
        signal::pulse(scu_source::ERU_IOUT + n as u16, ctx);
    }
}
