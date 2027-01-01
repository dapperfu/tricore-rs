//! Firmware files.

use crate::exit::{Result, load, say};
use std::path::Path;
use tricore_debug::Firmware;

pub fn read(path: &Path) -> Result<Firmware> {
    let name = path.display();
    let bytes = std::fs::read(path).map_err(|e| load(format!("{name}: {e}")))?;
    let firmware = Firmware::parse(&bytes).map_err(|e| load(format!("{name}: {e}")))?;
    for note in &firmware.notes {
        say!("{name}: {note}");
    }
    Ok(firmware)
}

/// `0x80000020 <main+0x4>`, or only the address.
pub fn place(firmware: &Firmware, address: u32) -> String {
    match describe(firmware, address) {
        Some(symbol) => format!("0x{address:08X} <{symbol}>"),
        None => format!("0x{address:08X}"),
    }
}

/// Programs are linked for the cached or for the non-cached view of the flash, and run in both.
pub fn describe(firmware: &Firmware, address: u32) -> Option<String> {
    let other = match address >> 28 {
        8 | 0xA => address ^ 0x2000_0000,
        _ => address,
    };
    let symbols = &firmware.symbols;
    symbols
        .describe(address)
        .or_else(|| symbols.describe(other))
}
