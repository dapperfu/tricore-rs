//! Global control of eight output channels: TGC0 and TGC1 of a TOM, AGC of an ATOM.
use super::cmu::{read_enables, write_enables};
use crate::regs::{bit, field};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupReg {
    Global,
    EndisCtrl,
    EndisStat,
    TimeBase,
    OutenCtrl,
    OutenStat,
    ForceUpdate,
    IntTrig,
}

/// The eight channels as bit masks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    update: u8,
    endis_ctrl: u16,
    outen_ctrl: u16,
    force: u8,
    reset_counter: u8,
    int_trig: u8,
    time_base: u32,
}

/// What a trigger does to a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Strobe {
    pub force: bool,
    pub reset_counter: bool,
    /// 01 disables, 10 enables.
    pub channel: u32,
    pub output: u32,
}

const TB_TRIG: u32 = 24;

/// A control field is changed by 00, 01 and 10, and left alone by 11.
fn merge_pairs(old: u16, data: u32) -> u16 {
    let keep: u32 = (0..8)
        .filter(|n| data >> (2 * n) & 3 == 3)
        .map(|n| 3 << (2 * n))
        .sum();
    (u32::from(old) & keep | data & !keep) as u16
}

impl Group {
    pub fn updates(&self, n: usize) -> bool {
        self.update >> (n & 7) & 1 != 0
    }
    /// Whether the trigger output of a channel triggers the group.
    pub fn triggered_by(&self, n: usize) -> bool {
        self.int_trig >> (n & 7) & 1 != 0
    }
    pub fn strobe(&self, n: usize) -> Strobe {
        let n = n as u32 & 7;
        Strobe {
            force: self.force >> n & 1 != 0,
            reset_counter: self.reset_counter >> n & 1 != 0,
            channel: field(u32::from(self.endis_ctrl), 2 * n, 2),
            output: field(u32::from(self.outen_ctrl), 2 * n, 2),
        }
    }
    /// The time base and the value that trigger the group.
    pub fn time_trigger(&self) -> Option<(usize, u32)> {
        bit(self.time_base, TB_TRIG).then(|| {
            let base = field(self.time_base, 25, 2) as usize;
            (base, self.time_base & 0xFF_FFFF)
        })
    }
    pub fn time_triggered(&mut self) {
        self.time_base &= !(1 << TB_TRIG);
    }
    /// The two status registers are those of the channels.
    pub fn read(&self, reg: GroupReg) -> u32 {
        match reg {
            GroupReg::Global => read_enables(u32::from(self.update), 8) << 16,
            GroupReg::EndisCtrl => u32::from(self.endis_ctrl),
            GroupReg::OutenCtrl => u32::from(self.outen_ctrl),
            GroupReg::ForceUpdate => {
                read_enables(u32::from(self.force), 8)
                    | read_enables(u32::from(self.reset_counter), 8) << 16
            }
            GroupReg::IntTrig => read_enables(u32::from(self.int_trig), 8),
            GroupReg::TimeBase => self.time_base,
            GroupReg::EndisStat | GroupReg::OutenStat => 0,
        }
    }
    pub fn write(&mut self, reg: GroupReg, data: u32) {
        let pairs = |old: u8, data: u32| write_enables(u32::from(old), data, 8) as u8;
        match reg {
            GroupReg::Global => self.update = pairs(self.update, data >> 16),
            GroupReg::EndisCtrl => self.endis_ctrl = merge_pairs(self.endis_ctrl, data),
            GroupReg::OutenCtrl => self.outen_ctrl = merge_pairs(self.outen_ctrl, data),
            GroupReg::ForceUpdate => {
                self.force = pairs(self.force, data);
                self.reset_counter = pairs(self.reset_counter, data >> 16);
            }
            GroupReg::IntTrig => self.int_trig = pairs(self.int_trig, data),
            GroupReg::TimeBase => self.time_base = data & 0x07FF_FFFF,
            GroupReg::EndisStat | GroupReg::OutenStat => {}
        }
    }
}
