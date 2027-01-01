//! Parts outside the chip that react to levels or act on their own.

mod can;
mod eeprom;
mod serial;
mod spi;

pub use can::{CanBus, CanEntry, CanNode};
pub use eeprom::Eeprom;
pub use serial::{Received, Terminal};
pub use spi::SpiDevice;

use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_nets::{Drive, Logic, NetState, NetValue};

/// Input limits of the parts, TTL levels in microvolts.
const LOW_MAX: i64 = 800_000;
const HIGH_MIN: i64 = 2_000_000;

/// What an input of a part makes of a net. `None` is no valid level.
pub(crate) fn digital(state: NetState) -> Option<bool> {
    match state.value {
        NetValue::Digital(Logic::Low) => Some(false),
        NetValue::Digital(Logic::High) => Some(true),
        NetValue::Digital(_) => None,
        NetValue::Analog(uv) if uv <= LOW_MAX => Some(false),
        NetValue::Analog(uv) => (uv >= HIGH_MIN).then_some(true),
    }
}

/// Purpose: One contract for all parts, so that the board needs no knowledge of any of them.
/// Constraints: After `advance(now)`, `next_event` is later than `now`.
pub(crate) trait Part {
    /// The level on a pin changed.
    fn input(&mut self, now: SimTime, pin: usize, level: Option<bool>);
    /// What the part puts on a pin now.
    fn output(&self, pin: usize) -> Drive;
    fn next_event(&self) -> Option<SimTime>;
    /// Handles everything due at or before `now`.
    fn advance(&mut self, now: SimTime);
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) enum AnyPart {
    Terminal(Box<Terminal>),
    Can(Box<CanBus>),
    Spi(SpiDevice),
    Eeprom(Eeprom),
}

impl AnyPart {
    pub fn get(&self) -> &dyn Part {
        match self {
            AnyPart::Terminal(p) => p.as_ref(),
            AnyPart::Can(p) => p.as_ref(),
            AnyPart::Spi(p) => p,
            AnyPart::Eeprom(p) => p,
        }
    }
    pub fn get_mut(&mut self) -> &mut dyn Part {
        match self {
            AnyPart::Terminal(p) => p.as_mut(),
            AnyPart::Can(p) => p.as_mut(),
            AnyPart::Spi(p) => p,
            AnyPart::Eeprom(p) => p,
        }
    }
}
