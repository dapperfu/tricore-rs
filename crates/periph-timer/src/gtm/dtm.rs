//! Dead time units behind the outputs of TOM channels 0 to 7 and of most ATOMs.
use super::cmu::CmuClock;
use crate::clock::NEVER;
use crate::regs::{Fault, bit, field};
use serde::{Deserialize, Serialize};

/// Clock of a dead time counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DtmClock {
    /// SYS_CLK, the clock of the cluster.
    Cluster,
    Cmu(CmuClock),
}

/// One side of a dead time path: it follows its input down at once, and up after the delay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Side {
    high: bool,
    /// When the output follows a rising input.
    due: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Channel {
    input: bool,
    /// The input delayed at its rising edges, and the inverse input delayed at its own.
    sides: [Side; 2],
    /// CHz_DTV: RELRISE and RELFALL.
    reload: u32,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            input: true,
            sides: [
                Side {
                    high: true,
                    due: NEVER,
                },
                Side {
                    high: false,
                    due: NEVER,
                },
            ],
            reload: 0,
        }
    }
}

/// A dead time module with four channels.
///
/// Modeled: feed-through, dead time insertion, polarity, constant level and output swap.
/// Reference: iLLD IfxGtm_Dtm.h and IfxGtm_Pwm.c. Which edge each reload value delays is from
/// the field names RELRISE and RELFALL; the family manual is not available locally.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dtm {
    ctrl: u32,
    ctrl1: u32,
    ctrl2: u32,
    ctrl2_shadow: u32,
    channels: [Channel; 4],
}

const DTV_BITS: u32 = 0x03FF_03FF;
/// SWAP of each channel.
const CTRL1_BITS: u32 = 0x0808_0808;

impl Dtm {
    pub fn clock(&self, atom: bool) -> DtmClock {
        DtmClock::Cmu(match (field(self.ctrl, 0, 2), atom) {
            (0, _) => return DtmClock::Cluster,
            (1, _) => CmuClock::Clk(0),
            (n, true) => CmuClock::Clk(n as u8 - 1),
            (n, false) => CmuClock::Fx(n as u8 - 2),
        })
    }
    /// The next expiry of a dead time.
    pub fn next(&self) -> u64 {
        let due = self.channels.iter().flat_map(|c| c.sides.map(|s| s.due));
        due.min().unwrap_or(NEVER)
    }
    /// Applies the input level of a channel at `now`. `after(n)` is the tick of the n-th clock
    /// edge after `now`.
    pub fn input(&mut self, channel: usize, level: bool, now: u64, after: impl Fn(u64) -> u64) {
        let Some(c) = self.channels.get_mut(channel) else {
            return;
        };
        if c.input == level {
            return;
        }
        c.input = level;
        let reload = c.reload;
        for (side, low) in c.sides.iter_mut().zip([0, 16]) {
            let rises = level == (low == 0);
            let delay = u64::from(field(reload, low, 10));
            let due = if delay == 0 { now } else { after(delay) };
            side.high = rises && due <= now;
            side.due = if rises && !side.high { due } else { NEVER };
        }
    }
    pub fn advance(&mut self, now: u64) {
        for side in self.channels.iter_mut().flat_map(|c| c.sides.iter_mut()) {
            if side.due <= now {
                side.high = true;
                side.due = NEVER;
            }
        }
    }
    /// Levels of OUT and OUT_N of a channel.
    pub fn outputs(&self, channel: usize) -> [bool; 2] {
        let Some(c) = self.channels.get(channel) else {
            return [false; 2];
        };
        let base = 8 * channel as u32;
        let swap = bit(self.ctrl1, base + 3);
        let paths = [0, 1].map(|n| {
            let control = field(self.ctrl2, base + 4 * n, 4);
            let level = if bit(control, 1) {
                bit(control, 2)
            } else if bit(control, 3) {
                c.sides[n as usize].high
            } else {
                c.input
            };
            level != bit(control, 0)
        });
        if swap { [paths[1], paths[0]] } else { paths }
    }
    pub fn read(&self, reg: u32) -> Result<u32, Fault> {
        Ok(match reg {
            0x00 => self.ctrl,
            0x04 => self.ctrl1,
            0x08 => self.ctrl2,
            0x0C => self.ctrl2_shadow,
            0x10 | 0x28 => 0,
            0x14..=0x20 => self.channels[(reg as usize - 0x14) / 4].reload,
            0x24 => return Err(Fault::Unsupported("DTM channel shadow register")),
            _ => return Err(Fault::Denied),
        })
    }
    pub fn write(&mut self, reg: u32, data: u32) -> Result<(), Fault> {
        match reg {
            0x00 if field(data, 2, 7) != 0 => {
                return Err(Fault::Unsupported("DTM update modes other than immediate"));
            }
            // SHUT_OFF_RST has no effect while no shut-off is configured.
            0x00 => self.ctrl = data & 3,
            0x04 if data & !CTRL1_BITS != 0 => {
                return Err(Fault::Unsupported(
                    "DTM special functions, shift and cross dead time",
                ));
            }
            0x04 => self.ctrl1 = data & CTRL1_BITS,
            // Whether the polarity also inverts a constant level is not known.
            0x08 if data & data >> 1 & 0x1111_1111 != 0 => {
                return Err(Fault::Unsupported("DTM constant output with inversion"));
            }
            0x08 => self.ctrl2 = data,
            0x0C => self.ctrl2_shadow = data,
            0x10 if data != 0 => return Err(Fault::Unsupported("DTM phase shift unit")),
            0x28 if data != 0 => return Err(Fault::Unsupported("DTM input selection")),
            0x10 | 0x28 => {}
            0x14..=0x20 => self.channels[(reg as usize - 0x14) / 4].reload = data & DTV_BITS,
            0x24 => return Err(Fault::Unsupported("DTM channel shadow register")),
            _ => return Err(Fault::Denied),
        }
        Ok(())
    }
}
