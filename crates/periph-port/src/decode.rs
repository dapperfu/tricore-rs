//! Meaning of the register fields of one pin.
use crate::def::LvdsKind;
use sim_pads::{DriverMode, Lvds, PadConfig, Pull};

/// Output multiplexer position of a module that PCSR puts in control of a pin.
pub const SELECT_CONTROLLER: u8 = 8;

/// Added to the input level class while PDx selects speed grade 4, which switches a pad that has
/// an RGMII input buffer to it.
pub const LEVEL_GRADE_4: u8 = 4;

pub const LPCR_RX_CONTROL: u32 = 1 << 0;
pub const LPCR_RX_EN: u32 = 1 << 1;
pub const LPCR_TERM: u32 = 1 << 2;
pub const LPCR_TX_CONTROL: u32 = 1 << 8;
pub const LPCR_TX_EN: u32 = 1 << 9;

/// Purpose: Turn the 5-bit PCx field and the 4-bit PDR nibble into a pad configuration.
/// Rationale: The input buffer and its hysteresis have no enable on a port pin, so reading back an
/// output always works. The analog path of a shared pad is a wire and always open, too.
/// Requirements: None
/// Plans: 73@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: AURIX TC37x User's Manual V2.0.0, tables 95, 113 to 116
pub fn pad_config(pc: u8, pdr: u8) -> PadConfig {
    let grade = pdr & 3;
    let level = pdr >> 2 & 3;
    let base = PadConfig {
        input_enable: true,
        analog_enable: true,
        hysteresis: true,
        input_level: if grade == 3 { LEVEL_GRADE_4 } else { 0 } + level,
        drive_strength: grade,
        ..PadConfig::default()
    };
    if pc & 0x10 == 0 {
        return match pc & 3 {
            1 => pulled(base, Pull::Down),
            2 => pulled(base, Pull::Up),
            _ => base,
        };
    }
    PadConfig {
        select: pc & 7,
        output_enable: true,
        mode: if pc & 8 == 0 {
            DriverMode::PushPull
        } else {
            DriverMode::OpenDrain
        },
        ..base
    }
}

pub fn pulled(config: PadConfig, pull: Pull) -> PadConfig {
    PadConfig {
        pull_enable: true,
        pull,
        ..config
    }
}

/// The pad with its digital functions off, pulls included.
pub fn disabled(config: PadConfig) -> PadConfig {
    PadConfig {
        drive_strength: config.drive_strength,
        input_level: config.input_level,
        analog_enable: true,
        ..PadConfig::default()
    }
}

/// Reference: AURIX TC37x User's Manual V2.0.0, 14.3, registers LPCRx
pub fn lvds(kind: LvdsKind, lpcr: u32) -> Lvds {
    match kind {
        LvdsKind::Receive if lpcr & LPCR_RX_EN != 0 => Lvds::Receive {
            terminated: lpcr & LPCR_TERM != 0,
        },
        LvdsKind::Transmit if lpcr & LPCR_TX_EN != 0 => Lvds::Transmit {
            amplitude: (lpcr >> 10 & 3) as u8,
        },
        _ => Lvds::Off,
    }
}
