//! Time base unit: free-running time stamps TS0 to TS2.
use super::cmu::{Cmu, CmuClock, read_enables, write_enables};
use crate::regs::{Fault, field};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Base {
    ctrl: u32,
    value: u32,
    /// Edges of the clock that `value` contains.
    seen: u64,
}

/// Reference: iLLD IfxGtm_Tbu.h and the register fields. The family manual is not available
/// locally.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tbu {
    enabled: u8,
    bases: [Base; 3],
}

const LOW_RES: u32 = 1;
const ANGLE: Fault = Fault::Unsupported("TBU angle clock modes, which need the DPLL");

fn bits(n: usize) -> u32 {
    if n == 0 { 0x7FF_FFFF } else { 0xFF_FFFF }
}

impl Tbu {
    fn clock(base: &Base) -> CmuClock {
        CmuClock::Clk(field(base.ctrl, 1, 3) as u8)
    }
    fn running(&self, n: usize) -> bool {
        self.enabled >> n & 1 != 0
    }
    /// Counts up to `now` with the clocks as they are before a change.
    pub fn sync(&mut self, now: u64, cmu: &Cmu, divider: u64) {
        for n in 0..self.bases.len() {
            let value = self.value(n, now, cmu, divider);
            self.bases[n].value = value;
        }
        self.restart(now, cmu, divider);
    }
    /// Takes the edge counts of the clocks again, after a change.
    pub fn restart(&mut self, now: u64, cmu: &Cmu, divider: u64) {
        for base in &mut self.bases {
            let clock = cmu.clock(Self::clock(base), divider);
            base.seen = clock.map_or(0, |c| c.edges(now));
        }
    }
    fn value(&self, n: usize, now: u64, cmu: &Cmu, divider: u64) -> u32 {
        let Some(base) = self.bases.get(n) else {
            return 0;
        };
        let edges = match cmu.clock(Self::clock(base), divider) {
            Some(clock) if self.running(n) => clock.edges(now).saturating_sub(base.seen),
            _ => 0,
        };
        base.value.wrapping_add(edges as u32) & bits(n)
    }
    /// The 24-bit time stamp that the channels see. `high` takes bits 3 to 26 of TS0.
    pub fn stamp(&self, n: usize, high: bool, now: u64, cmu: &Cmu, divider: u64) -> u32 {
        let value = self.value(n, now, cmu, divider);
        (if high && n == 0 { value >> 3 } else { value }) & 0xFF_FFFF
    }
    /// The tick at which time stamp `n` counts to `target`, after `now`.
    pub fn when(&self, n: usize, target: u32, now: u64, cmu: &Cmu, divider: u64) -> Option<u64> {
        let base = self.bases.get(n)?;
        let clock = cmu.clock(Self::clock(base), divider)?;
        if !self.running(n) {
            return None;
        }
        let value = self.value(n, now, cmu, divider);
        let (target, wrap) = if n == 0 && base.ctrl & LOW_RES != 0 {
            (target << 3 & bits(0), bits(0))
        } else {
            (target & 0xFF_FFFF, 0xFF_FFFF)
        };
        let ahead = match target.wrapping_sub(value) & wrap {
            0 => u64::from(wrap) + 1,
            n => u64::from(n),
        };
        Some(clock.tick_of(clock.edges(now) + ahead))
    }
    /// `reg` is the offset from the start of the TBU registers.
    pub fn read(&self, reg: u32, now: u64, cmu: &Cmu, divider: u64) -> Result<u32, Fault> {
        let n = (reg as usize).wrapping_sub(4) / 8;
        Ok(match reg {
            0x00 => read_enables(u32::from(self.enabled), 3),
            0x04 | 0x0C | 0x14 => self.bases[n].ctrl,
            0x08 | 0x10 | 0x18 => self.value(n, now, cmu, divider),
            _ => return Err(Fault::Unsupported("TBU channel 3")),
        })
    }
    /// The caller calls `sync` before and `restart` after.
    pub fn write(&mut self, reg: u32, data: u32) -> Result<(), Fault> {
        let n = (reg as usize).wrapping_sub(4) / 8;
        match reg {
            0x00 if field(data, 6, 2) == 2 => return Err(Fault::Unsupported("TBU channel 3")),
            0x00 => self.enabled = write_enables(u32::from(self.enabled), data, 3) as u8,
            0x0C | 0x14 if data & 1 != 0 => return Err(ANGLE),
            // Control and base are locked while the channel runs.
            0x04 | 0x0C | 0x14 if !self.running(n) => self.bases[n].ctrl = data & 0xF,
            0x08 | 0x10 | 0x18 if !self.running(n) => self.bases[n].value = data & bits(n),
            0x04..=0x18 => {}
            _ => return Err(Fault::Unsupported("TBU channel 3")),
        }
        Ok(())
    }
}
