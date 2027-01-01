//! Numbers of the internal signals between the system models and the rest of the device.
//! Device definitions use them to route `Effect::Trigger` and the calls of `trigger`.

/// Sources of `Effect::Trigger` of the SCU.
pub mod scu_source {
    /// Level: the emergency stop of the ports is active.
    pub const EMERGENCY_STOP: u16 = 0;
    /// `NMI + n`: each `true` is one new non-maskable trap request to CPU n. `false` follows when
    /// no enabled request flag is left.
    pub const NMI: u16 = 0x10;
    /// `IDLE + n`, level: CPU n shall stop fetching until an interrupt, trap or run request.
    /// The device answers the end of idle with [`super::scu_sink::WAKE`].
    pub const IDLE: u16 = 0x20;
    /// `ERU_IOUT + n`, pulse: trigger output n of the external request unit.
    pub const ERU_IOUT: u16 = 0x30;
    /// `ERU_PDOUT + n`, level: pattern detection output n.
    pub const ERU_PDOUT: u16 = 0x38;
    /// `STM_KEEP + n`, level: an application reset leaves STMn running. Goes to
    /// [`super::stm_sink::KEEP`].
    pub const STM_KEEP: u16 = 0x28;
    /// `ALARM_WATCHDOG + n`, pulse: SMU alarm ALM8[10 + n] for an overflow or a wrong access of WDTCPUn.
    pub const ALARM_WATCHDOG: u16 = 0x40;
    /// The same for WDTS: ALM8[16].
    pub const ALARM_WATCHDOG_SAFETY: u16 = 0x48;
    /// The same for the time-out of EICON0 and of SEICON0.
    pub const ALARM_GLOBAL_ENDINIT: u16 = 0x49;
    pub const ALARM_GLOBAL_SAFETY_ENDINIT: u16 = 0x4A;
    /// With each alarm of a watchdog, pulse: ALM8[17].
    pub const ALARM_ANY_WATCHDOG: u16 = 0x4B;
    /// Pulse when the selected pin begins to ask for the emergency stop: ALM8[19].
    pub const ALARM_EMERGENCY_STOP: u16 = 0x4D;
    /// Level of SYSCON.CCTRIG0: starts T12 and T13 of both CCU6 together.
    pub const CAPTURE_COMPARE: u16 = 0x4C;
}

/// Sinks of `trigger` of the SCU. Sinks 0 to 63 are the inputs of the external request unit:
/// `8 * channel + input`, where input A is 0. They equal the numbers of the ports `REQ<n><letter>`.
pub mod scu_sink {
    /// `STM_RESET + n`, rising edge: reset request of STMn, from its STMIR0.
    pub const STM_RESET: u16 = 0x40;
    /// Rising edge: reset request of the SMU.
    pub const SMU_RESET: u16 = 0x50;
    /// Rising edge: NMI request of the SMU.
    pub const SMU_NMI: u16 = 0x51;
    /// Rising edge: emergency stop request of the SMU.
    pub const SMU_EMERGENCY_STOP: u16 = 0x52;
    /// `WAKE + n`: CPU n left the idle state.
    pub const WAKE: u16 = 0x60;
}

/// Sources of `Effect::Trigger` of the STM: `STMIR0` and `STMIR1`, as pulses. They go to the
/// external request unit and the reset control, next to the service requests `SR0` and `SR1`.
pub mod stm_source {
    pub const STMIR0: u16 = 0;
    pub const STMIR1: u16 = 1;
}

/// Sinks of `trigger` of the STM.
pub mod stm_sink {
    /// Level: ARSTDIS of the SCU protects this timer from an application reset.
    pub const KEEP: u16 = 0;
}

use sim_periph::{Ctx, Effect};

pub(crate) fn level(source: u16, level: bool, ctx: &mut Ctx) {
    ctx.push(Effect::Trigger { source, level });
}

pub(crate) fn pulse(source: u16, ctx: &mut Ctx) {
    level(source, true, ctx);
    level(source, false, ctx);
}
