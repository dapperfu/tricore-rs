//! A board: device, nets and components.
//!
//! [`Board`] holds the device and everything on its pads. Every part is addressed by a name: a
//! pad such as `P00.5`, or what the board calls it, such as `LED1`. Parts see the nets and not
//! the registers, so they show what the firmware really brought out to its pads.
#![forbid(unsafe_code)]

mod action;
mod board;
mod names;
mod parts;
pub mod quantity;
mod state;
mod table;
mod vcd;
mod wave;

pub use action::{Action, PadFault, Stimulus, frame_text, parse_bytes, parse_frame};
pub use board::{Board, BoardOptions, CAN_NETWORK, CanPads, LedState, LedStatus};
pub use names::{labels, resolve};
pub use parts::{CanBus, CanEntry, CanNode, Eeprom, Received, SpiDevice, Terminal};
pub use periph_can::{CanFormat, CanFrame, fd_len};
pub use table::{PadMode, PadRow};
pub use vcd::to_vcd;
pub use wave::{Level, Periods, Trace, Wave};
