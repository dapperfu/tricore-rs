//! Registers of the DMU.
use crate::registers::{Register, guard::*, word};
use sim_periph::ResetKind;

pub const STATUS: u32 = 0x10;
pub const CONTROL: u32 = 0x14;
pub const OPERATION: u32 = 0x18;
pub const PROTECT: u32 = 0x1C;
pub const CONFIRM: u32 = 0x20;
pub const EER: u32 = 0x30;
pub const ERRSR: u32 = 0x34;
pub const CLRE: u32 = 0x38;
pub const ECCR: u32 = 0x40;
pub const ECCS: u32 = 0x44;
pub const ECCC: u32 = 0x48;
pub const PSTATUS: u32 = 0x60;
pub const PCONTROL: u32 = 0x64;
pub const PROCONUSR: u32 = 0x74;
pub const PROCONDF: u32 = 0x88;
pub const PROCONDBG: u32 = 0x90;
pub const SUSPEND: u32 = 0xF0;
/// Bank registers, in steps of `BANK_STRIDE`.
pub const BANKS: u32 = 0x1_0000;
pub const BANK_STRIDE: u32 = 0x100;
pub const PROCON_P: u32 = BANKS;
pub const PROCON_OTP: u32 = BANKS + 0x40;
pub const PROCON_WOP: u32 = BANKS + 0x80;
pub const HSM_CONFIG: u32 = 0x3_0000;
pub const HSM_CONFIG_END: u32 = 0x3_0044;

const NO_MANUAL: &str = "the family manual is not available locally";
const HSM: &str = "only the HSM reaches this register, and no HSM is modeled";

const fn bank(offset: u32, name: &'static str) -> Register {
    word(offset, name).row(6, BANK_STRIDE)
}

pub const TABLE: &[Register] = &[
    word(0x08, "HF_ID").unsupported(NO_MANUAL),
    word(STATUS, "HF_STATUS"),
    word(CONTROL, "HF_CONTROL")
        .writable(P | SV | E, 0)
        .unmodeled(0x3B0),
    word(OPERATION, "HF_OPERATION").kept_until(ResetKind::System),
    word(PROTECT, "HF_PROTECT"),
    word(CONFIRM, "HF_CONFIRM").row(3, 4),
    word(EER, "HF_EER").writable(P | SV, 0x8000_001F),
    word(ERRSR, "HF_ERRSR"),
    word(CLRE, "HF_CLRE").writable(P | SV, 0),
    word(ECCR, "HF_ECCR"),
    word(ECCS, "HF_ECCS"),
    word(ECCC, "HF_ECCC")
        .writable(P | SV | E, 0xC000_0000)
        .unmodeled(0x3000_0000),
    word(0x4C, "HF_ECCW")
        .writable(P | SV | E, 0x003F_FFFF)
        .unmodeled(0xF000_0000),
    word(0x50, "HF_CCONTROL")
        .writable(P | SV, 3)
        .kept_until(ResetKind::System),
    word(PSTATUS, "HF_PSTATUS"),
    word(PCONTROL, "HF_PCONTROL").writable(P | SV, 0xC003_0003),
    word(0x68, "HF_PWAIT")
        .writable(P | SV | E, 0x073F_073F)
        .kept_until(ResetKind::System),
    word(0x6C, "HF_DWAIT")
        .writable(P | SV | E, 0x0007_00FF)
        .kept_until(ResetKind::System),
    word(PROCONUSR, "HF_PROCONUSR"),
    word(0x80, "HF_PROCON").row(5, 4),
    word(SUSPEND, "HF_SUSPEND").writable(P, 0),
    word(0xF4, "HF_MARGIN").writable(P, 0).unmodeled(0x103),
    word(0xF8, "HF_ACCEN1").writable(SV | SE, 0),
    word(0xFC, "HF_ACCEN0").writable(SV | SE, !0).reset(!0),
    bank(PROCON_P, "HP_PROCON_P0"),
    bank(PROCON_P + 0x04, "HP_PROCON_P1"),
    bank(PROCON_P + 0x08, "HP_PROCON_P2"),
    bank(PROCON_P + 0x0C, "HP_PROCON_P3"),
    bank(PROCON_P + 0x10, "HP_PROCON_P4"),
    bank(PROCON_P + 0x14, "HP_PROCON_P5"),
    bank(PROCON_OTP, "HP_PROCON_OTP0"),
    bank(PROCON_OTP + 0x04, "HP_PROCON_OTP1"),
    bank(PROCON_OTP + 0x08, "HP_PROCON_OTP2"),
    bank(PROCON_OTP + 0x0C, "HP_PROCON_OTP3"),
    bank(PROCON_OTP + 0x10, "HP_PROCON_OTP4"),
    bank(PROCON_OTP + 0x14, "HP_PROCON_OTP5"),
    bank(PROCON_WOP, "HP_PROCON_WOP0"),
    bank(PROCON_WOP + 0x04, "HP_PROCON_WOP1"),
    bank(PROCON_WOP + 0x08, "HP_PROCON_WOP2"),
    bank(PROCON_WOP + 0x0C, "HP_PROCON_WOP3"),
    bank(PROCON_WOP + 0x10, "HP_PROCON_WOP4"),
    bank(PROCON_WOP + 0x14, "HP_PROCON_WOP5"),
    bank(BANKS + 0xA0, "HP_ECPRIO_P0"),
    bank(BANKS + 0xA4, "HP_ECPRIO_P1"),
    bank(BANKS + 0xA8, "HP_ECPRIO_P2"),
    bank(BANKS + 0xAC, "HP_ECPRIO_P3"),
    bank(BANKS + 0xB0, "HP_ECPRIO_P4"),
    bank(BANKS + 0xB4, "HP_ECPRIO_P5"),
    word(0x2_0010, "SF_STATUS").unsupported(HSM),
    word(0x2_0014, "SF_CONTROL").unsupported(HSM),
    word(0x2_0018, "SF_OPERATION").unsupported(HSM),
    word(0x2_0030, "SF_EER").unsupported(HSM).row(3, 4),
    word(0x2_0040, "SF_ECC").unsupported(HSM).row(4, 4),
    word(0x2_0074, "SF_PROCONUSR").unsupported(HSM),
    word(0x2_00E8, "SF_SUSPEND").unsupported(HSM).row(2, 4),
    word(HSM_CONFIG, "SP_PROCONHSM").row(6, 4),
    word(0x3_0040, "SP_PROCONHSM"),
];
