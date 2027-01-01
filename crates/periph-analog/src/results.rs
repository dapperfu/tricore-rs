//! Result registers: reduction, filters, difference, FIFO, maximum and minimum.
use crate::bits::{field, flag};
use serde::{Deserialize, Serialize};

/// Filter coefficients a, b and c for DRCTR 0 to 13: `y = a x + b x1 + c x2`.
const FIR: [[u16; 3]; 14] = [
    [2, 1, 0],
    [1, 2, 0],
    [2, 0, 1],
    [1, 1, 1],
    [1, 0, 2],
    [3, 1, 0],
    [2, 2, 0],
    [1, 3, 0],
    [3, 0, 1],
    [2, 1, 1],
    [1, 2, 1],
    [2, 0, 2],
    [1, 1, 2],
    [1, 0, 3],
];
/// Coefficients a and b for DRCTR 14 and 15: `y = a x + y1 / b`.
const IIR: [[u16; 2]; 2] = [[2, 2], [3, 4]];

/// A conversion result on its way to a register, already aligned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Converted {
    pub value: u16,
    pub channel: u8,
    pub emux: u8,
    /// Request source, for CRS.
    pub source: u8,
    /// Group, for GNR of the global result register.
    pub group: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultRegister {
    value: u16,
    /// Values that are still missing in an accumulation.
    missing: u8,
    channel: u8,
    emux: u8,
    source: u8,
    group: u8,
    valid: bool,
    history: [u16; 2],
}

impl ResultRegister {
    pub fn valid(&self) -> bool {
        self.valid
    }
    pub fn value(&self) -> u16 {
        self.value
    }
    fn word(&self, middle: u8) -> u32 {
        u32::from(self.value)
            | u32::from(middle & 0xF) << 16
            | u32::from(self.channel & 0x1F) << 20
            | u32::from(self.emux & 7) << 25
            | u32::from(self.source & 3) << 28
            | flag(self.valid, 31)
    }
    /// GxRES, with DRC.
    pub fn group_word(&self) -> u32 {
        self.word(self.missing)
    }
    /// GLOBRES, with GNR.
    pub fn global_word(&self) -> u32 {
        self.word(self.group)
    }
    pub fn clear(&mut self) {
        self.valid = false;
        self.missing = 0;
    }
    /// Takes the result out. Returns whether there was a valid one.
    pub fn read(&mut self) -> bool {
        std::mem::take(&mut self.valid)
    }
    /// Adds `count + 1` values. VF of an unread older result stays set meanwhile, and DRC tells
    /// that the value is not complete.
    pub fn accumulate(&mut self, c: Converted, count: u8) {
        if self.missing == 0 {
            self.value = c.value;
            self.missing = count;
        } else {
            self.value = self.value.wrapping_add(c.value);
            self.missing -= 1;
        }
        self.valid |= self.missing == 0;
        self.tag(c);
    }
    fn replace(&mut self, c: Converted, value: u16) {
        self.value = value;
        self.missing = 0;
        self.valid = true;
        self.tag(c);
    }
    fn tag(&mut self, c: Converted) {
        self.channel = c.channel;
        self.emux = c.emux;
        self.source = c.source;
        self.group = c.group;
    }
    fn filtered(&mut self, x: u16, selection: u8) -> u16 {
        if let Some([a, b]) = selection
            .checked_sub(14)
            .and_then(|i| IIR.get(usize::from(i)))
        {
            return a.wrapping_mul(x).wrapping_add(self.value / b);
        }
        let [a, b, c] = FIR[usize::from(selection.min(13))];
        let [x1, x2] = self.history;
        self.history = [x, x1];
        a.wrapping_mul(x)
            .wrapping_add(b.wrapping_mul(x1))
            .wrapping_add(c.wrapping_mul(x2))
    }
}

/// The sixteen result registers of a group with their control registers.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultBank {
    registers: [ResultRegister; 16],
    control: [u32; 16],
}

impl ResultBank {
    pub fn register(&self, n: u8) -> ResultRegister {
        self.registers[usize::from(n & 15)]
    }
    pub fn control(&self, n: u8) -> u32 {
        self.control[usize::from(n & 15)]
    }
    pub fn set_control(&mut self, n: u8, word: u32) {
        self.control[usize::from(n & 15)] = word;
    }
    /// Software writes a value, for example the operand of the difference mode.
    pub fn set_value(&mut self, n: u8, value: u16) {
        self.registers[usize::from(n & 15)].value = value;
    }
    pub fn clear(&mut self, n: u8) {
        self.registers[usize::from(n & 15)].clear();
    }
    /// One bit for each register with a valid result.
    pub fn valid_flags(&self) -> u32 {
        (0..16)
            .map(|n| flag(self.register(n).valid, u32::from(n)))
            .sum()
    }
    /// Whether wait-for-read holds back a conversion for register `n`.
    pub fn blocks(&self, n: u8) -> bool {
        self.control(n) >> 24 & 1 != 0 && self.register(n).valid
    }
    /// Stores a conversion result. Returns one bit for each register with a new valid result.
    pub fn store(&mut self, n: u8, c: Converted) -> u32 {
        let control = self.control(n);
        let operand = self.registers[0].value;
        let register = &mut self.registers[usize::from(n & 15)];
        let selection = field(control, 16, 4) as u8;
        let new = match field(control, 25, 2) {
            2 => !register.valid || c.value > register.value,
            3 => !register.valid || c.value < register.value,
            _ => true,
        };
        if !new {
            return 0;
        }
        match field(control, 20, 2) {
            0 => register.accumulate(c, selection),
            1 => {
                let value = register.filtered(c.value, selection);
                register.replace(c, value);
            }
            _ => register.replace(c, c.value.wrapping_sub(operand)),
        }
        let complete = register.missing == 0;
        flag(complete, u32::from(n & 15)) | self.shift()
    }
    /// Takes the result out of register `n` and lets a FIFO behind it move up.
    pub fn read(&mut self, n: u8) -> (bool, u32) {
        let valid = self.registers[usize::from(n & 15)].read();
        (valid, self.shift())
    }
    /// Moves results down a FIFO as long as there is a free stage.
    fn shift(&mut self) -> u32 {
        let mut arrived = 0;
        while let Some(n) = (0..15).find(|&n| self.can_shift(n)) {
            let moved = self.registers[n + 1];
            self.registers[n + 1].read();
            self.registers[n] = moved;
            arrived |= 1 << n;
        }
        arrived
    }
    fn can_shift(&self, n: usize) -> bool {
        let above = &self.registers[n + 1];
        field(self.control[n], 25, 2) == 1
            && !self.registers[n].valid
            && above.valid
            && above.missing == 0
    }
}
