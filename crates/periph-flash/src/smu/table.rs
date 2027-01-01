//! Registers, alarm groups and signal numbers of the SMU.
use crate::registers::{Register, guard::*, word};
use sim_periph::ResetKind;

pub const CMD: u32 = 0x20;
pub const STS: u32 = 0x24;
pub const FSP: u32 = 0x28;
pub const AGC: u32 = 0x2C;
pub const RTC: u32 = 0x30;
pub const KEYS: u32 = 0x34;
pub const DBG: u32 = 0x38;
pub const PCTL: u32 = 0x3C;
pub const AFCNT: u32 = 0x40;
pub const RTAC: u32 = 0x60;
pub const AEX: u32 = 0x70;
pub const AEXCLR: u32 = 0x74;
pub const AGCF: u32 = 0x100;
pub const AGFSP: u32 = 0x190;
pub const AG: u32 = 0x1C0;
pub const AD: u32 = 0x200;
pub const RMCTL: u32 = 0x300;
pub const RMEF: u32 = 0x304;
pub const RMSTS: u32 = 0x308;
pub const GROUPS: u32 = 12;

/// A configuration register.
const SAFE: u8 = SV | P | SE | WHOLE;

const fn flags(group: u32, number: u32, name: &'static str) -> Register {
    word(AGCF + group * 12 + number * 4, name).writable(SAFE, !0)
}

/// A recovery timer register that has two alarms of group 8 after a reset.
const fn recovery(number: u32, first: u32, second: u32, name: &'static str) -> Register {
    word(RTAC + number * 4, name)
        .writable(SAFE, 0x01FF_01FF)
        .reset((second << 4 | 8) << 16 | first << 4 | 8)
}

/// After a reset the watchdog alarms request an NMI and the recovery timer alarms a reset.
/// A watchdog that nobody serves resets the device without any SMU set-up, so the recovery timers
/// must start with the watchdog alarms. The values of RTC and RTAC that do this are assumed: the
/// time is that of FSP, and the appendix refers to the family manual.
/// Reference: Watchdog_1_KIT_TC375_LK, README, AURIX_code_examples
pub const TABLE: &[Register] = &[
    word(0x00, "CLC").writable(SV | P, 9),
    word(0x08, "ID").unsupported("the family manual is not available locally"),
    word(CMD, "CMD").writable(SV | P | WHOLE, 0),
    word(STS, "STS")
        .writable(SV | P | WHOLE, 0)
        .unmodeled(0x000F_13FF),
    word(FSP, "FSP")
        .writable(SAFE, 0xFFC0_009F)
        .unmodeled(0x60)
        .reset(0x003F_FF00)
        .kept_until(ResetKind::PowerOn),
    word(AGC, "AGC").writable(SAFE, 0x3F3F_0777),
    word(RTC, "RTC")
        .writable(SAFE, 0xFFFF_FF03)
        .reset(0x003F_FF03),
    word(KEYS, "KEYS").writable(SAFE, 0xFFFF),
    word(DBG, "DBG"),
    word(PCTL, "PCTL")
        .writable(SAFE, 0x8F)
        .unmodeled(0x30)
        .kept_until(ResetKind::PowerOn),
    word(AFCNT, "AFCNT").kept_until(ResetKind::PowerOn),
    recovery(0, 10, 11, "RTAC00"),
    recovery(1, 12, 13, "RTAC01"),
    recovery(2, 14, 15, "RTAC10"),
    recovery(3, 16, 16, "RTAC11"),
    word(AEX, "AEX"),
    word(AEXCLR, "AEXCLR").writable(SAFE, 0),
    word(AGCF, "AG0_7CF").writable(SAFE, !0).row(24, 4),
    flags(8, 0, "AG8CF0").reset(0x0001_FC00),
    flags(8, 1, "AG8CF1"),
    flags(8, 2, "AG8CF2").reset(0x0001_FC00),
    word(AGCF + 9 * 12, "AG9CF").writable(SAFE, !0).row(3, 4),
    flags(10, 0, "AG10CF0"),
    flags(10, 1, "AG10CF1").reset(0x0003_0000),
    flags(10, 2, "AG10CF2").reset(0x0003_0000),
    word(AGCF + 11 * 12, "AG11CF").writable(SAFE, !0).row(3, 4),
    word(AGFSP, "AGFSP").writable(SAFE, !0).row(10, 4),
    word(AGFSP + 40, "AG10FSP")
        .writable(SAFE, !0)
        .reset(0x0003_0000),
    word(AGFSP + 44, "AG11FSP").writable(SAFE, !0),
    word(AG, "AG").writable(SAFE, 0).row(GROUPS, 4),
    word(AD, "AD").row(GROUPS, 4).kept_until(ResetKind::PowerOn),
    word(RMCTL, "RMCTL").writable(SAFE, 0x7FF),
    word(RMEF, "RMEF").writable(SAFE, 0),
    word(RMSTS, "RMSTS").writable(SAFE, 0),
    word(0x7E8, "OCS").unsupported("debug suspend and trigger output"),
    word(0x7F8, "ACCEN1"),
    word(0x7FC, "ACCEN0").writable(SV | SE, !0).reset(!0),
];

/// The alarms of each group that a device has.
pub type Alarms = [u32; GROUPS as usize];

/// Alarm configuration registers of the TC37x manual, 15.3.1.1.
pub const TC37X_ALARMS: &Alarms = &[
    0x01C0_7FF7,
    0x01C0_7FF7,
    0x01C0_7FF2,
    0,
    0,
    0,
    0x03BF_FDF7,
    0xFFD3_F007,
    0xFEFF_1FFF,
    0x0003_802B,
    0x0077_FFFF,
    0x0000_373F,
];
/// Alarm configuration registers and alarm tables of the TC36x manual, 15.3.1.1 and 15.4.2.
pub const TC36X_ALARMS: &Alarms = &[
    0x01C0_7FF7,
    0x01C0_7FF7,
    0,
    0,
    0,
    0,
    0x03BF_FDF7,
    0xFFD2_0007,
    0xFEFF_0FFF,
    0x0003_802B,
    0x0077_FFFF,
    0x0000_363C,
];
/// Alarm configuration registers and alarm tables of the TC38x manual, 15.3.1.1 and 15.4.2.
pub const TC38X_ALARMS: &Alarms = &[
    0x01C0_7FF7,
    0x01C0_7FF7,
    0x01C0_7FF7,
    0x01C0_7FF7,
    0,
    0,
    0x03BF_FDF7,
    0xFFD3_F007,
    0xFEFF_3FFF,
    0x0003_802B,
    0x0077_FFFF,
    0x0000_373F,
];
/// Alarm names of iLLD for the TC33x.
pub const TC33X_ALARMS: &Alarms = &[
    0x01C1_FFFF,
    0,
    0,
    0,
    0,
    0,
    0x03BF_FDFF,
    0xFFFF_F007,
    0xFEFF_07FF,
    0x0073_802B,
    0x0077_FFFF,
    0x0000_33FF,
];
/// Alarm names of iLLD for the TC39x.
pub const TC39X_ALARMS: &Alarms = &[
    0x01C1_FFFF,
    0x01C0_7FF7,
    0x01C0_7FF7,
    0x01C0_7FF7,
    0x01C0_7FF6,
    0x01C0_7FF6,
    0x03BF_FDFF,
    0xFFFF_F1FF,
    0xFEFF_FFFF,
    0xF0F3_802B,
    0x0077_FFFF,
    0x0000_3FFF,
];

/// Sink number of `trigger` for alarm `ALM<group>[<index>]`. A rising edge is an alarm event.
pub const fn alarm(group: u16, index: u16) -> u16 {
    group * 32 + index
}

/// Sources of `Effect::Trigger` of the SMU.
pub mod smu_source {
    /// Pulse: reset request to the SCU, which selects the kind of reset.
    pub const RESET: u16 = 0;
    /// Pulse: non-maskable trap request to the SCU.
    pub const NMI: u16 = 1;
    /// Pulse: emergency stop request to the SCU.
    pub const EMERGENCY_STOP: u16 = 2;
    /// Level: the state machine is in the RUN state.
    pub const RUN: u16 = 3;
    /// Level: the alive test holds ALM21[16] of the standby part active.
    pub const ALIVE_TEST: u16 = 4;
}
