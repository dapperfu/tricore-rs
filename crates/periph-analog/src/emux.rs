//! External multiplexer control of one group.
//!
//! The iLLD names the modes and fields. How the steps run has no local source: a sequence starts
//! at EMUXSET, counts down to 0 and starts again, one step for each conversion of a selected
//! channel. Sequence mode repeats the conversion itself until step 0 is done.
use crate::bits::{Lanes, bit, field};
use serde::{Deserialize, Serialize};

const SEQUENCE: u32 = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Emux {
    control: u32,
    /// EMUXCS, the channels in bit mask selection.
    channels: u32,
    actual: u8,
    next: u8,
}

impl Emux {
    pub fn control(&self) -> u32 {
        self.control | u32::from(self.actual) << 16
    }
    pub fn channels(&self) -> u32 {
        self.channels
    }
    pub fn write_channels(&mut self, w: Lanes) {
        self.channels = w.merge(self.channels, 0xFFFF);
    }
    /// All configuration fields need EMXWC in the same write.
    pub fn write_control(&mut self, w: Lanes) {
        if w.strobe(15) {
            self.control = w.merge(self.control, 0x01F0_7077);
            self.next = self.start();
            if self.mode() == 0 {
                self.actual = self.start();
            }
        }
    }
    fn start(&self) -> u8 {
        field(self.control, 0, 3) as u8
    }
    fn mode(&self) -> u32 {
        field(self.control, 4, 3)
    }
    fn selects(&self, channel: u8) -> bool {
        let by_mask = bit(self.control, 14);
        self.mode() != 0
            && if by_mask {
                bit(self.channels, u32::from(channel & 15))
            } else {
                field(self.control, 20, 5) == u32::from(channel)
            }
    }
    /// The setting and whether the sample time STCE applies, for a conversion of `channel`.
    pub fn plan(&self, channel: u8) -> Option<(u8, bool)> {
        self.selects(channel)
            .then(|| (self.next, bit(self.control, 13) || self.next != self.actual))
    }
    /// A conversion of a selected channel starts.
    pub fn advance(&mut self) {
        self.actual = self.next;
        if self.mode() > 1 {
            self.next = self.next.checked_sub(1).unwrap_or(self.start());
        }
    }
    /// Whether the conversion that ends with `setting` is followed by the next step.
    pub fn continues(&self, channel: u8, setting: u8) -> bool {
        self.mode() == SEQUENCE && self.selects(channel) && setting != 0
    }
    /// The level of the select lines, in Gray code if EMXCOD is set.
    pub fn lines(&self) -> u8 {
        if bit(self.control, 12) {
            self.actual ^ self.actual >> 1
        } else {
            self.actual
        }
    }
}
