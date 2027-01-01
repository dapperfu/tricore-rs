//! The definitions that ship with the crate. Each is parsed once, when it is first asked for.

use std::sync::OnceLock;

use crate::board::Board;
use crate::device::{Device, DeviceTexts};
use crate::error::{DefinitionError, Text, parse};
use crate::validate;

macro_rules! text {
    ($path:expr) => {
        Text {
            file: concat!("definitions/", $path, ".toml"),
            text: include_str!(concat!("../../../definitions/", $path, ".toml")),
        }
    };
}

macro_rules! device {
    ($name:literal, $file:literal, [$($package:literal),*]) => {
        Entry {
            names: &[$name],
            text: DeviceTexts {
                device: text!(concat!("devices/", $file)),
                requests: text!(concat!("devices/", $file, "-requests")),
                pads: text!(concat!("devices/", $file, "-pads")),
                packages: &[$(text!(concat!("packages/", $file, "-", $package))),*],
            },
            cell: OnceLock::new(),
        }
    };
}

struct Entry<T, V> {
    /// The name, then the aliases.
    names: &'static [&'static str],
    text: T,
    cell: OnceLock<Result<V, DefinitionError>>,
}

static DEVICES: [Entry<DeviceTexts<'static>, Device>; 5] = [
    device!(
        "TC33x",
        "tc33x",
        ["tqfp80", "tqfp100", "tqfp144", "lfbga180", "lfbga292"]
    ),
    device!(
        "TC36x",
        "tc36x",
        ["tqfp144", "lqfp144", "lqfp176", "lfbga180", "lfbga292"]
    ),
    device!("TC37x", "tc37x", ["lqfp176", "lfbga292"]),
    device!("TC38x", "tc38x", ["lfbga292", "lfbga516"]),
    device!("TC39x", "tc39x", ["lfbga292", "lfbga292-adas", "lfbga516"]),
];

static BOARDS: [Entry<Text<'static>, Board>; 4] = [
    Entry {
        names: &["KIT_A2G_TC375_LITE", "TC375_LK"],
        text: text!("boards/kit-a2g-tc375-lite"),
        cell: OnceLock::new(),
    },
    Entry {
        names: &["KIT_A2G_TC334_LITE", "TC334_LK"],
        text: text!("boards/kit-a2g-tc334-lite"),
        cell: OnceLock::new(),
    },
    Entry {
        names: &["ShieldBuddy_TC375", "TC375_SB"],
        text: text!("boards/shieldbuddy-tc375"),
        cell: OnceLock::new(),
    },
    Entry {
        names: &["KIT_A2G_TC397_TFT", "KIT_A2G_TC397_5V_TFT", "TC397_TFT"],
        text: text!("boards/kit-a2g-tc397-tft"),
        cell: OnceLock::new(),
    },
];

fn names<T, V>(entries: &'static [Entry<T, V>]) -> impl Iterator<Item = &'static str> {
    entries.iter().map(|e| e.names[0])
}

fn unknown<T, V>(
    what: &'static str,
    name: &str,
    entries: &'static [Entry<T, V>],
) -> DefinitionError {
    DefinitionError::Unknown {
        what,
        name: name.to_owned(),
        known: names(entries).map(str::to_owned).collect(),
    }
}

/// The names of all device families, in ascending order.
pub fn devices() -> impl Iterator<Item = &'static str> {
    names(&DEVICES)
}

/// The names of all boards.
pub fn boards() -> impl Iterator<Item = &'static str> {
    names(&BOARDS)
}

/// A device family by its name (`TC37x`), or by a part of it (`TC375`, `TC375TP`). Case does
/// not matter.
pub fn device(name: &str) -> Result<&'static Device, DefinitionError> {
    let error = || unknown("device", name, &DEVICES);
    let upper = name.to_ascii_uppercase();
    let family = upper.get(..4).ok_or_else(error)?;
    let entry = DEVICES.iter().find(|e| e.names[0].starts_with(family));
    let entry = entry.ok_or_else(error)?;
    let load = || Device::load(entry.text);
    let device = entry
        .cell
        .get_or_init(load)
        .as_ref()
        .map_err(Clone::clone)?;
    let is_family = upper == entry.names[0].to_ascii_uppercase();
    if is_family || (upper.len() > family.len() && device.variants(&upper).next().is_some()) {
        Ok(device)
    } else {
        Err(error())
    }
}

/// A board by its name or an alias. Case does not matter.
pub fn board(name: &str) -> Result<&'static Board, DefinitionError> {
    let named = |known: &&str| known.eq_ignore_ascii_case(name);
    let entry = BOARDS
        .iter()
        .find(|e| e.names.iter().any(named))
        .ok_or_else(|| unknown("board", name, &BOARDS))?;
    let load = || Board::load(entry.text);
    entry.cell.get_or_init(load).as_ref().map_err(Clone::clone)
}

impl Board {
    /// Parse a board and validate it against the built-in device that it names.
    pub fn load(source: Text<'_>) -> Result<Self, DefinitionError> {
        let board: Self = parse(source)?;
        let problems = validate::board(&board, device(&board.device)?, source.file);
        if problems.is_empty() {
            Ok(board)
        } else {
            Err(DefinitionError::Invalid(problems))
        }
    }
}
