//! Clock management unit: the global divider, the configurable clocks and the fixed clocks.
use crate::clock::Divider;
use crate::regs::{Fault, field};
use serde::{Deserialize, Serialize};

/// A clock of the CMU, as the channels select it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CmuClock {
    Clk(u8),
    Fx(u8),
    None,
}

/// `GCLK = f * DEN / NUM`, `CLKz = GCLK / (CLK_CNT + 1)`, `FXCLKn = source / 16^n`.
///
/// Reference: iLLD IfxGtm_Cmu.c, and TC37x appendix section 26.3.1 for CMU_CLK_z_CTRL. The rest
/// is from knowledge of the GTM specification; the family manual is not available locally.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cmu {
    /// Bit z is set while CLKz runs, bits 8 to 10 are ECLK0 to ECLK2, bit 11 is FXCLK.
    enabled: u16,
    num: u32,
    den: u32,
    clk: [u32; 8],
    external: [[u32; 2]; 3],
    fx: u32,
    source: u32,
    /// When each configurable clock, and the fixed clocks, started.
    origin: [u64; 8],
    fx_origin: u64,
}

const ECLK1: u32 = 9;
const FX: u32 = 11;
const LINES: u32 = 12;

impl Default for Cmu {
    fn default() -> Self {
        Cmu {
            enabled: 0,
            num: 1,
            den: 1,
            clk: [0; 8],
            external: [[1; 2]; 3],
            fx: 0,
            source: 0,
            origin: [0; 8],
            fx_origin: 0,
        }
    }
}

/// Two-bit enable fields read 00 or 11. Writing 01 disables, 10 enables, the rest is ignored.
pub fn read_enables(bits: u32, count: u32) -> u32 {
    (0..count)
        .filter(|n| bits >> n & 1 != 0)
        .map(|n| 3 << (2 * n))
        .sum()
}
pub fn write_enables(old: u32, data: u32, count: u32) -> u32 {
    (0..count).fold(old, |bits, n| match data >> (2 * n) & 3 {
        1 => bits & !(1 << n),
        2 => bits | 1 << n,
        _ => bits,
    })
}

impl Cmu {
    fn running(&self, line: u32) -> bool {
        self.enabled >> line & 1 != 0
    }
    fn configurable(&self, z: usize, divider: u64) -> Option<Divider> {
        let gclk = u128::from(divider) * u128::from(self.num.max(1));
        let origin = *self.origin.get(z)?;
        Some(Divider {
            origin,
            num: gclk * (u128::from(self.clk.get(z)? & 0xFF_FFFF) + 1),
            // The specification requires NUM >= DEN. While software changes them one after the
            // other, a larger DEN acts like an equal one.
            den: u128::from(self.den.clamp(1, self.num.max(1))),
        })
    }
    /// The edges of a clock in module ticks, or `None` while it stands. `divider` is the clock
    /// divider of cluster 0, which feeds the CMU.
    pub fn clock(&self, clock: CmuClock, divider: u64) -> Option<Divider> {
        if divider == 0 {
            return None;
        }
        match clock {
            CmuClock::Clk(z) => {
                if !self.running(u32::from(z)) {
                    return None;
                }
                self.configurable(usize::from(z), divider)
            }
            CmuClock::Fx(n) => {
                if !self.running(FX) {
                    return None;
                }
                let source = match field(self.fx, 0, 4) {
                    0 => Divider {
                        origin: 0,
                        num: u128::from(divider) * u128::from(self.num.max(1)),
                        den: u128::from(self.den.clamp(1, self.num.max(1))),
                    },
                    z => {
                        let z = z - 1;
                        self.running(z)
                            .then(|| self.configurable(z as usize, divider))??
                    }
                };
                Some(Divider {
                    origin: self.fx_origin,
                    num: source.num << (4 * n),
                    den: source.den,
                })
            }
            CmuClock::None => None,
        }
    }
    /// `reg` is the offset from the start of the CMU registers.
    pub fn read(&self, reg: u32) -> Result<u32, Fault> {
        Ok(match reg {
            0x00 => read_enables(u32::from(self.enabled), LINES),
            0x04 => self.num,
            0x08 => self.den,
            0x0C..=0x28 => self.clk[(reg as usize - 0xC) / 4],
            0x2C..=0x40 => {
                let n = (reg as usize - 0x2C) / 4;
                self.external[n / 2][n % 2]
            }
            0x44 => self.fx,
            0x48 => 0,
            0x4C => self.source,
            _ => return Err(Fault::Denied),
        })
    }
    /// The caller brings all counters up to `now` before the write, and reads their clocks
    /// again after it.
    pub fn write(&mut self, reg: u32, data: u32, now: u64) -> Result<(), Fault> {
        match reg {
            0x00 => {
                let old = u32::from(self.enabled);
                let new = write_enables(old, data, LINES);
                let started = new & !old;
                for (z, origin) in self.origin.iter_mut().enumerate() {
                    if started >> z & 1 != 0 {
                        *origin = now;
                    }
                }
                if started >> FX & 1 != 0 {
                    self.fx_origin = now;
                }
                self.enabled = new as u16;
            }
            // The global divider is locked while a clock runs.
            0x04 if self.enabled == 0 => self.num = data & 0xFF_FFFF,
            0x08 if self.enabled == 0 => self.den = data & 0xFF_FFFF,
            0x04 | 0x08 => {}
            0x0C..=0x28 => {
                let z = (reg - 0xC) / 4;
                if field(data, 24, 2) != 0 && z >= 6 {
                    return Err(Fault::Unsupported("CMU_CLK6 and CMU_CLK7 from the DPLL"));
                }
                if !self.running(z) && !self.running(ECLK1) {
                    self.clk[z as usize] = data & 0xFF_FFFF;
                }
            }
            0x2C..=0x40 => {
                let n = (reg as usize - 0x2C) / 4;
                self.external[n / 2][n % 2] = data & 0xFF_FFFF;
            }
            0x44 => {
                if data & 0xF > 8 {
                    return Err(Fault::Denied);
                }
                if !self.running(FX) {
                    self.fx = data & 0xF;
                }
            }
            0x48 => {}
            0x4C => {
                if data != 0 {
                    return Err(Fault::Unsupported(
                        "external clock dividers as CMU clock source",
                    ));
                }
            }
            _ => return Err(Fault::Denied),
        }
        Ok(())
    }
}
