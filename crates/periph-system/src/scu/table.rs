//! The registers of the SCU with access rules and reset values.
//!
//! Access rules, reset classes and the reset values of RSTCON, CCUCON2, CCUCON5, TRAPDISx, LCLCON1,
//! STMEMx and RSTSTAT: TC37x User's Manual V2.0.0, chapter 9. Bit masks: iLLD
//! `IfxScu_regdef.h`. The other reset values are in the family manual, which is not available
//! locally. Those of the PLL and CCUCON registers below come from knowledge of the devices and
//! are not verified. Registers without a known value reset to zero.
use super::offset::*;
use crate::Device;
use crate::regs::Class::{Application as App, PowerOn as Cold, System as Sys};
use crate::regs::Guard::{self, Any, CpuEndinit, Endinit, Master, Never, Safety, SafetyOrCpu};
use crate::regs::{Class, Reg};

/// Result of the die temperature sensor at 25 degrees Celsius: 7.505 * (25 + 273.15). The factor
/// is that of the iLLD function `IfxDts_Dts_convertToCelsius`.
pub(crate) const ROOM_TEMPERATURE: u32 = 2238;

const fn rw(name: &'static str, off: u32, reset: u32, w: u32, guard: Guard, class: Class) -> Reg {
    Reg::new(name, off, reset, w, guard, class)
}

#[rustfmt::skip]
const COMMON: &[Reg] = &[
    Reg::absent("ID", 0x008),
    rw("OSCCON", OSCCON, 0x0000_0018, 0x0F9F_3EF8, Safety, Sys),
    Reg::ro("SYSPLLSTAT", SYSPLLSTAT, 0, Sys),
    // INSEL 2 (SYSCLK pin) has no model.
    rw("SYSPLLCON0", SYSPLLCON0, 0x4000_3A00, 0x4701_FE04, Safety, Sys).traps(0x8000_0000),
    rw("SYSPLLCON1", SYSPLLCON1, 0x0000_0005, 0x7, Safety, Sys),
    rw("SYSPLLCON2", 0x020, 0, 0xFFFF, Safety, Sys),
    Reg::ro("PERPLLSTAT", PERPLLSTAT, 0, Sys),
    rw("PERPLLCON0", PERPLLCON0, 0x0000_3E00, 0x0701_FE01, Safety, Sys),
    rw("PERPLLCON1", PERPLLCON1, 0x0000_0101, 0x707, Safety, Sys),
    rw("CCUCON0", CCUCON0, 0x0723_0113, 0x3FFF_7FFF, Safety, Sys),
    rw("CCUCON1", CCUCON1, 0x2121_0312, 0x3F3F_0FBF, Safety, Sys),
    rw("FDR", FDR, 0, 0x0000_C3FF, Safety, Sys),
    rw("EXTCON", EXTCON, 0, 0xFF3F_003D, Safety, Sys),
    rw("CCUCON2", CCUCON2, 0x0700_0101, 0x0700_3F0F, Safety, Sys),
    // The clock monitors raise SMU alarms on faults that the model never has. UP and LCK read zero.
    rw("CCUCON3", 0x044, 0, 0x1F1F, Safety, Sys),
    rw("CCUCON4", 0x048, 0, 0x03FF_FFFF, Safety, Sys),
    rw("CCUCON5", CCUCON5, 0x0000_0030, 0xFFF, Safety, Sys),
    Reg::ro("RSTSTAT", RSTSTAT, 0x1001_0000, Cold),
    rw("SWRSTCON", SWRSTCON, 0, 0, Endinit, Sys),
    rw("RSTCON2", RSTCON2, 0, 0xFFFF_0001, Endinit, Cold),
    rw("RSTCON3", 0x068, 0, 0, Endinit, Cold),
    rw("ESRCFG0", ESRCFG0, 0, 0x180, Endinit, Sys),
    rw("ESRCFG1", ESRCFG0 + 4, 0, 0x180, Endinit, Sys),
    rw("ESROCFG", 0x078, 0, 0, Endinit, Sys),
    // RAMINTM and SETLUDIS have no model.
    rw("SYSCON", SYSCON, 0, 0x101, Any, Sys).traps(0x1C),
    rw("PDR", 0x09C, 0, 0xFF, Endinit, Sys),
    rw("IOCR", IOCR, 0x0000_20E0, 0xF0F0, Any, Sys),
    rw("OUT", OUT, 0, 0x3, Any, Sys),
    rw("OMR", OMR, 0, 0, Any, Sys),
    Reg::ro("IN", IN, 0, Sys),
    rw("STCON", 0x0C4, 0x8000, 0, Never, App),
    // The meaning of its bits is not documented locally.
    Reg::absent("PMSTAT0", 0x0E4),
    rw("PMSWCR1", 0x0E8, 0, 0x1000, Safety, Cold).traps(0x7F00_0700),
    rw("EMSR", EMSR, 0, 0xF, Safety, App),
    rw("EMSSW", EMSSW, 0, 0, Any, App),
    Reg::ro("DTSCSTAT", 0x104, ROOM_TEMPERATURE, App),
    rw("DTSCLIM", 0x108, 0, 0x0FFF_4FFF, Any, App).traps(0x1000_0000),
    rw("TRAPDIS1", TRAPDIS1, 0x0000_FFFF, 0, Endinit, App),
    Reg::ro("TRAPSTAT", TRAPSTAT, 0, Sys),
    rw("TRAPSET", TRAPSET, 0, 0, Endinit, Sys),
    rw("TRAPCLR", TRAPCLR, 0, 0, Any, Sys),
    rw("TRAPDIS0", TRAPDIS0, 0xFFFF_FFFF, 0, Endinit, App),
    // Lockstep has no effect without a fault. LSEN is fixed at start-up.
    Reg::ro("LCLCON0", 0x134, 0x8001_0000, Cold),
    Reg::absent("LCLTEST", 0x13C),
    Reg::absent("MANID", 0x144),
    Reg::ro("SWAPCTRL", 0x14C, 0, Sys),
    rw("LBISTCTRL0", LBISTCTRL0, 1 << 28, 0x800F_FFFC, Safety, Cold).traps(0x4000_0001),
    rw("LBISTCTRL1", 0x168, 0, 0xFF07_FFFF, Safety, Cold),
    rw("LBISTCTRL2", 0x16C, 0, 0xFFF, Safety, Cold),
    Reg::ro("STMEM1", 0x184, 0, Cold),
    Reg::ro("STMEM2", 0x188, 0, Sys),
    rw("PDISC", 0x18C, 0, 0x3, Endinit, Sys),
    Reg::absent("PMTRCSR0", 0x198),
    Reg::absent("PMTRCSR1", 0x19C),
    Reg::absent("PMTRCSR2", 0x1A0),
    Reg::absent("PMTRCSR3", 0x1A4),
    Reg::ro("STMEM3", STMEM3, 0, Cold),
    Reg::ro("STMEM4", STMEM3 + 4, 0, Cold),
    Reg::ro("STMEM5", STMEM3 + 8, 0, Cold),
    Reg::ro("STMEM6", STMEM3 + 12, 0, Cold),
    rw("OVCCON", OVCCON, 0, 1 << 24, Guard::Supervisor, App),
    rw("EIFILT", 0x20C, 0, 0xFF00_0000, Safety, App).traps(0x0001_FFFF),
    Reg::ro("EIFR", EIFR, 0, App),
    rw("FMR", FMR, 0, 0, Any, App),
    Reg::ro("PDRR", PDRR, 0, App),
    rw("EICON0", EICON0, 0, 0, Any, App).word(),
    rw("EICON1", EICON0 + 4, 0, 0x2C, Endinit, App),
    Reg::ro("EISR", EICON0 + 8, 0, App),
    rw("WDTSCON0", WDTS, 0, 0, Any, App).word(),
    rw("WDTSCON1", WDTS + 4, 0, 0xFE2D, Safety, App).traps(WDT_UNMODELED),
    Reg::ro("WDTSSR", WDTS + 8, 0, App),
    rw("SEICON0", SEICON0, 0, 0, Any, App).word(),
    rw("SEICON1", SEICON0 + 4, 0, 0x2C, Safety, App),
    Reg::ro("SEISR", SEICON0 + 8, 0, App),
    // Access enable of the other masters. The bus does not check it, so a closed master passes.
    rw("ACCEN11", 0x3F0, 0, 0, Safety, App),
    rw("ACCEN10", 0x3F4, 0xFFFF_FFFF, 0xFFFF_FFFF, Safety, App),
    rw("ACCEN01", 0x3F8, 0, 0, Safety, App),
    rw("ACCEN00", 0x3FC, 0xFFFF_FFFF, 0xFFFF_FFFF, Safety, App),
];

/// UR, PAR and TCR: unlock restriction, automatic passwords and the time check.
const WDT_UNMODELED: u32 = 0x1C0;

/// STMEM3 to STMEM6 after the start-up software has passed all checks. TC37x manual, table 5.
pub(crate) const START_RECORDS: [[u32; 4]; 4] = [
    [0xA030_FB1F, 1, 0xA030_FB1F, 0xA030_FB1F],
    [0x2020_B84F, 1, 0x2020_B84F, 0x2020_B84F],
    [0x2020_088F, 1, 0x2020_088F, 0x2020_088F],
    // Application reset with the Ethernet clock off
    [0x2020_088F, 0x0020_0001, 0x2000_088F, 0x2020_088F],
];

const fn low_bits(n: u8) -> u32 {
    (1 << n) - 1
}

pub(crate) fn registers(d: &Device) -> Vec<Reg> {
    let mut regs = COMMON.to_vec();
    let cpus = d.cpus;
    regs.extend([
        Reg::ro("STSTAT", 0x0C0, d.start_status, Cold),
        Reg::ro("CHIPID", 0x140, d.chip_id, Cold),
        Reg::ro("LBISTCTRL3", 0x170, d.lbist_signature, Cold),
        // ESR0, ESR1, SMU and SW, then one field for each STM
        rw(
            "RSTCON",
            RSTCON,
            0x282,
            0x3CF | low_bits(2 * cpus) << 10,
            Safety,
            Cold,
        ),
        // CPU1 has the lockstep core that this register reports.
        Reg::ro(
            "LCLCON1",
            0x138,
            if cpus > 1 { 0x8001_0000 } else { 0 },
            Cold,
        ),
        rw("ARSTDIS", ARSTDIS, 0, low_bits(cpus), Endinit, Cold),
        rw("OVCENABLE", OVCENABLE, 0, low_bits(cpus), Safety, App),
    ]);
    for i in 0..4 {
        regs.push(rw("EICR", EICR0 + 4 * i, 0, 0x7F70_7F70, Safety, App));
        regs.push(rw("IGCR", IGCR0 + 4 * i, 0, 0xE0FF_E0FF, Safety, App));
    }
    // The appendices list these for more CPUs than the device has. Those have no function.
    for n in 0..cpus.max(2) {
        let off = CCUCON6 + 4 * u32::from(n);
        regs.push(rw("CCUCON6", off, 0, 0x3F, Safety, Sys));
    }
    for n in 0..6 {
        let off = PMCSR0 + 4 * u32::from(n);
        regs.push(rw("PMCSR", off, 0x100, 0x3, SafetyOrCpu(n), App));
    }
    for n in 0..cpus {
        let dog = WDTCPU + 12 * u32::from(n);
        regs.extend([
            rw("WDTCPUCON0", dog, 0, 0, Master(n), App).word(),
            rw("WDTCPUCON1", dog + 4, 0, 0xFE2C, CpuEndinit(n), App).traps(WDT_UNMODELED),
            Reg::ro("WDTCPUSR", dog + 8, 0, App),
        ]);
        // Each CPU has a byte with four disable bits. The rest of the byte stays set.
        let (off, shift) = if n < 4 {
            (TRAPDIS0, 8 * n)
        } else {
            (TRAPDIS1, 8 * (n - 4))
        };
        if let Some(r) = regs.iter_mut().find(|r| r.off == off) {
            r.w |= 0xF << shift;
        }
    }
    regs
}
