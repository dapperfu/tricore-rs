use crate::config::CoreConfig;
use crate::csfr::{self, Def, Rule};
use crate::protection::Protection;
use crate::sfr::ModuleRegisters;
use crate::timing::{Counters, Temporal};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use tricore_base::{Icr, Psw, Regs, Trap, TrapClass};
use tricore_memory::{Access, BusErrorKind};

/// Traps that do not belong to one instruction, as bits. A lower bit goes first.
///
/// The order, and the meaning of class 4 TIN 4 as the FPU trap, rest on the author's knowledge
/// of the architecture.
/// Reference: iLLD TC3xx, Cpu/Trap/IfxCpu_Trap.h, IfxCpu_Trap_Bus_Id
pub(crate) mod asynchronous {
    use tricore_base::TrapClass;
    pub const NMI: u8 = 1 << 0;
    /// Data access asynchronous error.
    pub const DAE: u8 = 1 << 1;
    /// Coprocessor: the FPU.
    pub const CAE: u8 = 1 << 2;
    /// Data memory integrity error.
    pub const DIE: u8 = 1 << 3;
    /// Temporal protection.
    pub const TAE: u8 = 1 << 4;

    pub const ALL: [(u8, TrapClass, u8); 5] = [
        (NMI, TrapClass::Nmi, 0),
        (DAE, TrapClass::Bus, 3),
        (CAE, TrapClass::Bus, 4),
        (DIE, TrapClass::Bus, 6),
        (TAE, TrapClass::Bus, 7),
    ];
}

/// Flags of DSTR.
pub(crate) mod dstr {
    pub const SRE: u32 = 1 << 0;
    pub const GAE: u32 = 1 << 1;
    pub const LBE: u32 = 1 << 2;
    pub const SCE: u32 = 1 << 17;
    pub const CAC: u32 = 1 << 18;
    pub const MPE: u32 = 1 << 19;
    pub const CLE: u32 = 1 << 20;
    pub const ALN: u32 = 1 << 24;
}
/// Store bus error in DATR.
const DATR_SBE: u32 = 1 << 3;

const SYSCON_FCDSF: u32 = 1 << 0;
const SYSCON_PROTEN: u32 = 1 << 1;
const SYSCON_TPROTEN: u32 = 1 << 2;
const SYSCON_U1_IOS: u32 = 1 << 17;
const SYSCON_BHALT: u32 = 1 << 24;
const COMPAT_SP: u32 = 1 << 4;
const FPU_TST: u32 = 1 << 0;
const FPU_TCL: u32 = 1 << 1;
const FPU_ENABLES: u32 = 0x1F << 18;
const SEGEN_AE: u32 = 1 << 31;
const CCTRL_CM: u32 = 1;
/// Event field of a trigger.
const EVTA: u32 = 7;

/// Everything of a CPU outside of the registers that instructions use directly.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct System {
    pub config: CoreConfig,
    /// Registers that only store a value, by offset, once written.
    values: BTreeMap<u16, u32>,
    pub protection: Protection,
    pub counters: Counters,
    pub temporal: Temporal,
    pub module: ModuleRegisters,
    fpu_trap_con: u32,
    pub asynchronous: u8,
    pub endinit_open: bool,
    pub safety_endinit_open: bool,
    /// DBGSR.DE: a debugger is attached.
    pub debug_enabled: bool,
    /// Halted by a debugger.
    pub halted: bool,
}

fn unsupported<T>(what: String) -> Result<T, BusErrorKind> {
    Err(BusErrorKind::Unsupported { what })
}

impl System {
    pub fn new(config: CoreConfig) -> Self {
        System {
            config,
            values: BTreeMap::new(),
            protection: Protection::default(),
            counters: Counters::default(),
            temporal: Temporal::default(),
            module: ModuleRegisters::default(),
            fpu_trap_con: 0,
            asynchronous: 0,
            endinit_open: false,
            safety_endinit_open: false,
            debug_enabled: false,
            halted: false,
        }
    }

    /// The state of the directly used registers after a reset.
    pub fn reset_registers(&self, pc: u32) -> Regs {
        let reset = |offset| csfr::at(offset).and_then(|(d, _)| d.reset).unwrap_or(0);
        Regs {
            pc: pc & !1,
            psw: Psw::RESET,
            isp: reset(csfr::ISP),
            btv: reset(csfr::BTV),
            compat: reset(csfr::COMPAT),
            syscon: if self.config.boot_halt {
                SYSCON_BHALT
            } else {
                0
            },
            ..Regs::default()
        }
    }

    pub fn stopped(&self, regs: &Regs) -> bool {
        self.halted || regs.syscon & SYSCON_BHALT != 0
    }
    pub fn protected(&self, regs: &Regs) -> bool {
        regs.syscon & SYSCON_PROTEN != 0
    }
    pub fn timers_run(&self, regs: &Regs) -> bool {
        regs.syscon & SYSCON_TPROTEN != 0 && self.temporal.on()
    }
    /// The supervisor signal of a data access. SYSCON.U1_IOS lends it to user 1.
    pub fn supervisor(&self, regs: &Regs) -> bool {
        match regs.psw.io() {
            0 => false,
            1 => regs.syscon & SYSCON_U1_IOS != 0,
            _ => true,
        }
    }

    #[inline]
    pub fn tick(&mut self, regs: &Regs, cycles: u32, instructions: u32) {
        if self.counters.on() {
            self.counters.tick(cycles, instructions);
        }
        if self.timers_run(regs) && self.temporal.tick(cycles) {
            self.asynchronous |= asynchronous::TAE;
        }
    }

    fn flag(&mut self, offset: u16, bits: u32) {
        *self.values.entry(offset).or_insert(0) |= bits;
    }
    fn flags(&self, offset: u16) -> u32 {
        self.values.get(&offset).copied().unwrap_or(0)
    }

    /// Records a data error. DEADD keeps the first address until the software has cleared the
    /// flags (architecture manual not available locally).
    fn data_error(&mut self, register: u16, flag: u32, addr: u32) {
        if self.flags(csfr::DSTR) == 0 && self.flags(csfr::DATR) == 0 {
            self.values.insert(csfr::DEADD, addr);
        }
        self.flag(register, flag);
    }
    /// A data error of the running instruction.
    pub fn data_trap(&mut self, flag: u32, addr: u32, trap: Trap) -> Trap {
        self.data_error(csfr::DSTR, flag, addr);
        trap
    }
    pub fn store_error(&mut self, addr: u32) {
        self.data_error(csfr::DATR, DATR_SBE, addr);
        self.asynchronous |= asynchronous::DAE;
    }
    /// Program fetch synchronous error.
    pub fn fetch_trap(&mut self, flag: u32) -> Trap {
        self.flag(csfr::PSTR, flag);
        Trap::new(TrapClass::Bus, 1)
    }

    /// Records an uncorrectable memory error, unless one is recorded already.
    pub fn integrity_error(&mut self, access: Access, addr: u32) {
        const DETECTED: u32 = 1 << 0;
        const UNCORRECTABLE: u32 = 1 << 11;
        let fetch = access == Access::Fetch;
        let (config, a) = (&self.config, crate::cache::physical(addr));
        let (status, address, scratchpad) = if fetch {
            (csfr::PIETR, csfr::PIEAR, config.pspr())
        } else {
            (csfr::DIETR, csfr::DIEAR, config.dspr())
        };
        let source = if scratchpad.contains(a) {
            1 << 3
        } else if config.dlmu.contains(a) && !fetch {
            1 << 14
        } else if config.flash.contains(a) {
            1 << 15
        } else {
            1 << 4
        };
        if self.flags(status) & DETECTED == 0 {
            self.values
                .insert(status, DETECTED | UNCORRECTABLE | source);
            self.values.insert(address, addr);
        }
    }

    /// The enable bits of FPU_TRAP_CON while no FPU trap is recorded.
    #[inline]
    pub fn fpu_traps(&self) -> u32 {
        if self.fpu_trap_con & FPU_TST == 0 {
            self.fpu_trap_con & FPU_ENABLES
        } else {
            0
        }
    }
    /// Captures an FPU exception. `regs` is the state before the instruction.
    pub fn fpu_trap(&mut self, raised: u32, regs: &Regs, sources: [u32; 3]) {
        let rounding = regs.psw.0 >> 24 & 3;
        self.fpu_trap_con = self.fpu_trap_con & FPU_ENABLES | raised | rounding << 8 | FPU_TST;
        self.values.insert(csfr::FPU_TRAP_PC, regs.pc);
        let places = [
            csfr::FPU_TRAP_SRC1,
            csfr::FPU_TRAP_SRC2,
            csfr::FPU_TRAP_SRC3,
        ];
        self.values.extend(places.into_iter().zip(sources));
        self.asynchronous |= asynchronous::CAE;
    }

    /// Purpose: Give the value of a core register, wherever the emulator keeps it.
    /// Constraints: An offset without a register, and a register without a known value, are
    /// unsupported, so that no invented value reaches the guest.
    /// Requirements: None
    /// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
    pub fn read(&self, regs: &Regs, offset: u16) -> Result<u32, BusErrorKind> {
        let c = &self.config;
        Ok(match offset {
            csfr::PCXI => regs.pcxi,
            csfr::PSW => regs.psw.0,
            csfr::PC => regs.pc,
            csfr::SYSCON => regs.syscon,
            csfr::BIV => regs.biv,
            csfr::BTV => regs.btv,
            csfr::ISP => regs.isp,
            csfr::ICR => regs.icr.0,
            csfr::FCX => regs.fcx,
            csfr::LCX => regs.lcx,
            csfr::COMPAT => regs.compat,
            csfr::CORE_ID => c.core_id.into(),
            csfr::CUS_ID => u32::from(c.customer_id & 7),
            csfr::CPU_ID => match c.cpu_id {
                Some(id) => id,
                None => return unsupported("the value of CPU_ID is not configured".into()),
            },
            csfr::DCON2 => c.dspr_size >> 10 << 16 | c.dcache_size >> 10,
            csfr::PCON2 => c.pspr_size >> 10 << 16 | c.pcache_size >> 10,
            csfr::DBGSR => u32::from(self.debug_enabled) | u32::from(self.stopped(regs)) << 1,
            csfr::FPU_TRAP_CON => self.fpu_trap_con,
            csfr::FPU_TRAP_OPC if self.values.contains_key(&csfr::FPU_TRAP_PC) => {
                return unsupported("FPU_TRAP_OPC after a trap".into());
            }
            csfr::CCTRL => self.counters.control,
            csfr::CCNT..=csfr::M3CNT if offset.is_multiple_of(4) => {
                self.counters.count[usize::from(offset - csfr::CCNT) / 4]
            }
            csfr::TPS_CON => self.temporal.control,
            csfr::TPS_TIMER0..=csfr::TPS_TIMER2 if offset.is_multiple_of(4) => {
                self.temporal.timer[usize::from(offset - csfr::TPS_TIMER0) / 4]
            }
            _ => return self.stored(offset),
        })
    }

    fn stored(&self, offset: u16) -> Result<u32, BusErrorKind> {
        let Some((def, index)) = csfr::at(offset) else {
            return unsupported(format!("no core register at offset 0x{offset:04X}"));
        };
        let known = self.protection.value(offset);
        match known
            .or_else(|| self.values.get(&offset).copied())
            .or(def.reset)
        {
            Some(value) => Ok(value),
            None => unsupported(format!("reset value of {}", def.label(index))),
        }
    }

    fn open(&self, rule: Rule) -> bool {
        match rule {
            Rule::Endinit => self.endinit_open,
            Rule::Safety => self.safety_endinit_open,
            Rule::Free | Rule::Flags | Rule::ReadOnly => true,
        }
    }

    /// Purpose: Write a core register for MTCR or for another bus master.
    /// Rationale: `Denied` means that ENDINIT protects the register now. What MTCR does then is
    /// not documented locally, so the core reports it. A bus master gets a bus error.
    /// Assumptions: Writes to read-only registers have no effect.
    /// Constraints: A value that turns on a function without a model is unsupported.
    /// Requirements: None
    /// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
    /// Reference: iLLD TC3xx, Cpu/Std/IfxCpu.h, for the ENDINIT sequences
    pub fn write(&mut self, regs: &mut Regs, offset: u16, data: u32) -> Result<(), BusErrorKind> {
        let Some((def, index)) = csfr::at(offset) else {
            return unsupported(format!("no core register at offset 0x{offset:04X}"));
        };
        if def.rule == Rule::ReadOnly {
            return Ok(());
        }
        if !self.open(def.rule) {
            return Err(BusErrorKind::Denied);
        }
        let value = data & def.write;
        let refused = match offset {
            csfr::PC => "writing the PC of a running CPU",
            csfr::DBGSR => "debug control by software",
            csfr::SEGEN if value & SEGEN_AE != 0 => "SRI error injection",
            csfr::CCTRL if value & CCTRL_CM != 0 => "task counter mode",
            csfr::TPS_CLASS_EN if value != 0 => "exception timers",
            csfr::TR0_EVT..=csfr::TR7_ADR
                if self.debug_enabled && offset & 4 == 0 && value & EVTA != 0 =>
            {
                "debug triggers"
            }
            csfr::SYSCON if value & !regs.syscon & SYSCON_BHALT != 0 => "setting BHALT",
            _ if def.rule == Rule::Flags && value != 0 => "writing ones to error flags",
            _ => "",
        };
        if !refused.is_empty() {
            return unsupported(format!("{}: {refused}", def.label(index)));
        }
        if offset == csfr::SYSCON
            && regs.compat & COMPAT_SP == 0
            && !self.safety_endinit_open
            && (value ^ regs.syscon) & !SYSCON_FCDSF != 0
        {
            return Err(BusErrorKind::Denied);
        }
        self.store(regs, offset, def, data);
        Ok(())
    }

    /// Stores the writable bits, without regard to protection.
    pub fn store(&mut self, regs: &mut Regs, offset: u16, def: &Def, data: u32) {
        let merge = |old: u32| old & !def.write | data & def.write;
        let value = data & def.write;
        match offset {
            csfr::PCXI => regs.pcxi = value,
            csfr::PSW => regs.psw = Psw(value),
            csfr::PC => regs.pc = value,
            csfr::SYSCON => regs.syscon = value,
            csfr::BIV => regs.biv = value,
            csfr::BTV => regs.btv = value,
            csfr::ISP => regs.isp = value,
            csfr::ICR => regs.icr = Icr(merge(regs.icr.0)),
            csfr::FCX => regs.fcx = value,
            csfr::LCX => regs.lcx = value,
            csfr::COMPAT => regs.compat = merge(regs.compat),
            csfr::FPU_TRAP_CON => {
                let recorded = if data & FPU_TCL != 0 {
                    0
                } else {
                    self.fpu_trap_con & !FPU_ENABLES
                };
                self.fpu_trap_con = recorded | data & FPU_ENABLES;
            }
            csfr::CCTRL => self.counters.control = value,
            csfr::CCNT..=csfr::M3CNT => {
                self.counters.count[usize::from(offset - csfr::CCNT) / 4] = value;
            }
            csfr::TPS_TIMER0..=csfr::TPS_TIMER2 => {
                let n = usize::from(offset - csfr::TPS_TIMER0) / 4;
                self.temporal.start(n, value);
            }
            // The invalidation finishes at once, because the decoded code is always coherent.
            csfr::PCON1 => {}
            _ => match self.protection.cell(offset) {
                Some(cell) => *cell = value,
                None => {
                    self.values.insert(offset, value);
                }
            },
        }
    }
}
