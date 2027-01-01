use crate::cache::{Class, DecodeCache, physical};
use crate::config::CoreConfig;
use crate::csfr;
use crate::env::CoreEnv;
use crate::quick::Transfers;
use crate::system::{System, asynchronous};
use serde::{Deserialize, Serialize};
use std::fmt;
use tricore_base::{Flow, Regs, Trap, TrapClass};
use tricore_isa::{Insn, Op, decode, execute};
use tricore_isa_flow::context;
use tricore_memory::{Bus, BusErrorKind};

/// TIN of the context traps that the core raises or recognizes itself.
const FCD: u8 = 1;
const FCU: u8 = 4;

/// What a step did, apart from executing an instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The CPU is in WAIT. The next enabled interrupt or asynchronous trap wakes it.
    Waiting,
    /// A DEBUG instruction with debug mode enabled. The PC is at the next instruction.
    Debug,
    /// A trap handler was entered. A free context list depletion that follows another trap is
    /// not reported separately.
    Trapped { class: TrapClass, tin: u8 },
    /// Something without a model. The PC is still at the instruction, whose effects can be
    /// incomplete. The guest sees no trap.
    Unsupported(String),
    /// Halted by a debugger or by SYSCON.BHALT.
    Halted,
}

/// Outcome of one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// Nominal: 1 for an instruction, a trap or interrupt entry, and an idle step in WAIT. 0
    /// when nothing happened.
    pub cycles: u32,
    pub event: Option<Event>,
}

impl Step {
    const DONE: Self = Step {
        cycles: 1,
        event: None,
    };
    fn with(cycles: u32, event: Event) -> Self {
        Step {
            cycles,
            event: Some(event),
        }
    }
}

/// A bus that lets a CPU run many instructions in one call.
pub trait Paced: Bus {
    /// The next access belongs to the instruction `n` after the start of the call.
    fn at(&mut self, n: u64);
    /// An access had an effect that the caller has to look at before the next instruction.
    fn disturbed(&self) -> bool;
}

/// What `Core::advance` did.
#[derive(Debug)]
pub struct Advance {
    /// Completed instructions, without the one of `end`.
    pub count: u64,
    /// Address of the last instruction.
    pub pc: u32,
    /// A last step that did something else than complete an instruction.
    pub end: Option<Step>,
}

/// A saved state that does not fit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CoreStateError(String);

impl fmt::Display for CoreStateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CPU state cannot be restored: {}", self.0)
    }
}
impl std::error::Error for CoreStateError {}

/// One TC1.6.2P CPU.
///
/// Purpose: Execute instructions, traps and interrupts of one CPU on a bus.
/// Rationale: Each step does one thing, so that a device can interleave CPUs in a fixed order.
/// Constraints: Timing is nominal, one cycle for each instruction, and wait states of the bus
/// are ignored. Data and program caches are not modeled, so memory is always coherent.
/// Requirements: None
/// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Core {
    regs: Regs,
    sys: System,
    waiting: bool,
    acknowledged: Option<u8>,
    #[serde(skip)]
    code: DecodeCache,
}

fn message(trap: Trap) -> String {
    match trap {
        Trap::Unsupported(what) => what,
        Trap::Bus(error) => error.to_string(),
        Trap::Hardware { class, tin, .. } => format!("{class:?} trap {tin} during a trap entry"),
    }
}

impl Core {
    /// The CPU after a reset with PC 0.
    pub fn new(config: CoreConfig) -> Self {
        let sys = System::new(config);
        Core {
            regs: sys.reset_registers(0),
            sys,
            waiting: false,
            acknowledged: None,
            code: DecodeCache::default(),
        }
    }

    /// Purpose: Put every register in its reset state and start at `pc`.
    /// Constraints: The ENDINIT inputs and the debug enable are kept, because their sources are
    /// outside of the CPU. The pending interrupt is dropped, so the router has to offer it again.
    /// Requirements: None
    /// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
    pub fn reset(&mut self, pc: u32) {
        let fresh = System::new(self.sys.config);
        let old = std::mem::replace(&mut self.sys, fresh);
        self.sys.endinit_open = old.endinit_open;
        self.sys.safety_endinit_open = old.safety_endinit_open;
        self.sys.debug_enabled = old.debug_enabled;
        self.regs = self.sys.reset_registers(pc);
        self.waiting = false;
        self.acknowledged = None;
        self.code = DecodeCache::default();
    }

    pub fn config(&self) -> &CoreConfig {
        &self.sys.config
    }
    pub fn regs(&self) -> &Regs {
        &self.regs
    }
    pub fn regs_mut(&mut self) -> &mut Regs {
        &mut self.regs
    }
    pub fn waiting(&self) -> bool {
        self.waiting
    }
    /// Stopped by `halt` or by SYSCON.BHALT.
    pub fn halted(&self) -> bool {
        self.sys.stopped(&self.regs)
    }
    pub fn halt(&mut self) {
        self.sys.halted = true;
    }
    /// Ends a `halt`. It does not end a boot halt, which only a write to SYSCON does.
    pub fn resume(&mut self) {
        self.sys.halted = false;
    }
    /// DBGSR.DE. Without it the DEBUG instruction does nothing.
    pub fn set_debug_enabled(&mut self, on: bool) {
        self.sys.debug_enabled = on;
    }

    /// The highest priority that the interrupt router offers to this CPU, 0 for none.
    pub fn set_pending(&mut self, priority: u8) {
        self.regs.icr.set_pipn(priority.into());
    }
    /// The priority of the interrupt that the last step entered. The router clears its request.
    /// Until the next `set_pending` no interrupt is pending.
    pub fn take_acknowledged(&mut self) -> Option<u8> {
        self.acknowledged.take()
    }
    /// A trap request from the SCU: class 7.
    pub fn raise_nmi(&mut self) {
        self.sys.asynchronous |= asynchronous::NMI;
    }
    /// Whether the CPU ENDINIT of this CPU permits writes.
    pub fn set_endinit_open(&mut self, open: bool) {
        self.sys.endinit_open = open;
    }
    /// Whether the safety ENDINIT permits writes.
    pub fn set_safety_endinit_open(&mut self, open: bool) {
        self.sys.safety_endinit_open = open;
    }

    /// Tells the core that another master, a loader or a flash operation changed memory. The
    /// address is the one on the bus. The core sees its own writes.
    #[inline]
    pub fn code_written(&mut self, addr: u32, len: u32) {
        match len {
            0 => {}
            1..=8 => self.code.written(physical(addr), len),
            _ => self.code.forget(physical(addr), len),
        }
    }

    /// Like `code_written`, for a context save area.
    #[inline]
    pub fn area_written(&mut self, addr: u32) {
        self.code.area_written(physical(addr));
    }

    /// Lets time pass for the counters and timers while the CPU waits.
    pub fn idle(&mut self, cycles: u32) {
        self.sys.tick(&self.regs, cycles & 0x7FFF_FFFF, 0);
    }

    /// Counts `times` more runs of an instruction that left every register as it was and that
    /// used no memory, such as a jump to itself. The caller makes sure that nothing else happens
    /// in that time. Returns false, without effect, while the temporal protection timers run.
    pub fn repeat(&mut self, times: u32) -> bool {
        if self.sys.timers_run(&self.regs) {
            return false;
        }
        let times = times & 0x7FFF_FFFF;
        self.sys.tick(&self.regs, times, times);
        true
    }

    /// Whether the next step takes an interrupt or an asynchronous trap.
    pub fn attention(&self) -> bool {
        self.sys.asynchronous != 0 || self.interrupt().is_some()
    }
    #[inline]
    fn interrupt(&self) -> Option<u8> {
        let icr = self.regs.icr;
        (icr.ie() && icr.pipn() > icr.ccpn()).then_some(icr.pipn() as u8)
    }

    /// Purpose: Execute one instruction, or enter one trap or interrupt handler.
    /// Rationale: An instruction that traps and the entry to its handler are one step. An
    /// interrupt entry and an asynchronous trap entry are steps of their own.
    /// Assumptions: Asynchronous traps go before interrupts.
    /// Requirements: None
    /// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
    #[inline]
    pub fn step<B: Bus + ?Sized>(&mut self, bus: &mut B) -> Step {
        if self.sys.stopped(&self.regs) {
            return Step::with(0, Event::Halted);
        }
        let (step, instructions) = if self.attention() {
            self.waiting = false;
            (self.interrupted(bus), 0)
        } else if self.waiting {
            (Step::with(1, Event::Waiting), 0)
        } else {
            (self.instruction(bus), 1)
        };
        if step.cycles != 0 {
            self.sys.tick(&self.regs, step.cycles, instructions);
        }
        step
    }

    /// Purpose: Execute up to `limit` instructions that need no look at the rest of the device.
    /// Rationale: Interrupts, halts, timers and protection can only change by an instruction of
    /// class `Special` or by a bus access. So one look at the start replaces one for each
    /// instruction.
    /// Constraints: The result equals that of as many calls of `step`. It can stop anywhere,
    /// also at once, and then `step` has to go on.
    /// Requirements: None
    /// Plans: 39@plans/20270101_152202_faster-cpu-execution.md
    pub fn advance<B: Paced + ?Sized>(&mut self, bus: &mut B, limit: u64) -> Advance {
        let mut done = Advance {
            count: 0,
            pc: self.regs.pc,
            end: None,
        };
        let special = self.waiting
            || self.attention()
            || self.sys.stopped(&self.regs)
            || self.sys.protected(&self.regs)
            || self.sys.timers_run(&self.regs);
        if special {
            return done;
        }
        let limit = limit.min(0x7FFF_FFFF);
        let float = self.sys.fpu_traps() == 0;
        let mut count = 0;
        while count < limit {
            let pc = self.regs.pc;
            let Some(target) = self.code_target(pc) else {
                break;
            };
            let Some(line) = self.code.line(target) else {
                break;
            };
            done.pc = pc;
            let class = line.class;
            if class == Class::Quick {
                if let Some(next) = (line.quick)(&line.insn, &mut self.regs) {
                    self.regs.pc = next;
                    count += 1;
                    if next == pc {
                        break;
                    }
                    continue;
                }
            } else if class == Class::Transfer {
                let (handler, insn) = (Transfers::<B>::get(line.transfer), line.insn);
                bus.at(count);
                let mut env = CoreEnv {
                    sys: &mut self.sys,
                    bus,
                    code: &mut self.code,
                };
                if let Some(trap) = handler(&insn.operands, &mut self.regs, &mut env) {
                    done.end =
                        Some(self.finish(Err(*trap), (pc, insn.len.into(), self.regs.fcx), bus));
                    break;
                }
                self.regs.pc = pc.wrapping_add(insn.len.into());
                count += 1;
                if self.sys.asynchronous != 0 || bus.disturbed() {
                    break;
                }
                continue;
            }
            let memory = match class {
                Class::Plain | Class::Branch | Class::Quick => false,
                Class::Float if float => false,
                Class::Memory | Class::Transfer => true,
                Class::Float | Class::Special => break,
            };
            if memory {
                bus.at(count);
            }
            let insn = line.insn;
            let fcx = self.regs.fcx;
            let mut env = CoreEnv {
                sys: &mut self.sys,
                bus,
                code: &mut self.code,
            };
            match execute(&insn, &mut self.regs, &mut env) {
                Ok(Flow::Next) => self.regs.pc = pc.wrapping_add(insn.len.into()),
                Ok(Flow::Jump(target)) => {
                    self.regs.pc = target;
                    if class == Class::Memory
                        && let Some(event) = self.depleted(target, fcx)
                    {
                        done.end = Some(Step::with(1, event));
                        break;
                    }
                    if target == pc {
                        count += 1;
                        break;
                    }
                }
                other => {
                    done.end = Some(self.finish(other, (pc, insn.len.into(), fcx), bus));
                    break;
                }
            }
            count += 1;
            if memory && (self.sys.asynchronous != 0 || bus.disturbed()) {
                break;
            }
        }
        done.count = count;
        // The step of `end` counts like the others, if it took time.
        let last = done.end.as_ref().map_or(0, |step| step.cycles);
        let n = count as u32 + last;
        self.sys.tick(&self.regs, n, n);
        done
    }

    /// Physical address of an instruction while protection is off. `None` leaves a trap to `step`.
    #[inline(always)]
    fn code_target(&self, pc: u32) -> Option<u32> {
        if pc >> 30 == 2 {
            return Some(pc | 1 << 29);
        }
        let view = match pc >> 28 {
            0xC => self.sys.config.pspr(),
            0xD => self.sys.config.dspr(),
            0xE | 0xF => return None,
            _ => return Some(physical(pc)),
        };
        let offset = pc & 0x0FFF_FFFF;
        view.holds(offset, 2).then(|| physical(view.base + offset))
    }

    #[cold]
    fn interrupted<B: Bus + ?Sized>(&mut self, bus: &mut B) -> Step {
        let return_pc = self.regs.pc;
        let first = asynchronous::ALL
            .into_iter()
            .find(|(bit, ..)| self.sys.asynchronous & bit != 0);
        if let Some((bit, class, tin)) = first {
            let step = self.trap(class, tin, return_pc, bus);
            if step.cycles != 0 {
                self.sys.asynchronous &= !bit;
            }
            return step;
        }
        let Some(priority) = self.interrupt() else {
            return Step::with(0, Event::Waiting);
        };
        let mut env = CoreEnv {
            sys: &mut self.sys,
            bus,
            code: &mut self.code,
        };
        let fcx = self.regs.fcx;
        match context::enter_interrupt(priority, return_pc, &mut self.regs, &mut env) {
            Ok(()) => {
                self.acknowledged = Some(priority);
                self.regs.icr.set_pipn(0);
                match self.depleted(self.regs.pc, fcx) {
                    Some(event) => Step::with(1, event),
                    None => Step::DONE,
                }
            }
            Err(Trap::Hardware { class, tin, .. }) => self.trap(class, tin, return_pc, bus),
            Err(other) => Step::with(0, Event::Unsupported(message(other))),
        }
    }

    /// The FCD trap is entered inside the operation that saved a context. It shows as a jump to
    /// the vector of the context traps with SYSCON.FCDSF set and the TIN in D15. The TIN is the
    /// one of FCU when the trap itself found no save area.
    /// Rationale: Each save moves FCX, so a branch to the vector, such as an endless loop there, is
    /// no trap.
    /// Requirements: None
    /// Plans: 36@plans/20270101_152202_faster-cpu-execution.md
    fn depleted(&self, target: u32, fcx: u32) -> Option<Event> {
        const FCDSF: u32 = 1;
        let class = TrapClass::Context;
        let vector = self.regs.btv & !1 | (class as u32) << 5;
        if self.regs.fcx == fcx || target != vector || self.regs.syscon & FCDSF == 0 {
            return None;
        }
        [FCD, FCU]
            .into_iter()
            .find(|tin| self.regs.d[15] == u32::from(*tin))
            .map(|tin| Event::Trapped { class, tin })
    }

    #[cold]
    fn trap<B: Bus + ?Sized>(
        &mut self,
        class: TrapClass,
        tin: u8,
        return_pc: u32,
        bus: &mut B,
    ) -> Step {
        let mut env = CoreEnv {
            sys: &mut self.sys,
            bus,
            code: &mut self.code,
        };
        let mut cause = (class, tin);
        let mut entry = context::enter_trap(class, tin, return_pc, &mut self.regs, &mut env);
        if let Err(Trap::Hardware { .. }) = entry {
            // There is no save area for this trap. The handler of FCU starts without one.
            cause = (TrapClass::Context, FCU);
            entry = context::enter_trap(cause.0, cause.1, return_pc, &mut self.regs, &mut env);
        }
        match entry {
            Ok(()) => {
                let (class, tin) = cause;
                Step::with(1, Event::Trapped { class, tin })
            }
            Err(other) => Step::with(0, Event::Unsupported(message(other))),
        }
    }

    #[inline]
    fn instruction<B: Bus + ?Sized>(&mut self, bus: &mut B) -> Step {
        let pc = self.regs.pc;
        let mut len = 0;
        let fcx = self.regs.fcx;
        let result = self.run(bus, &mut len);
        self.finish(result, (pc, len, fcx), bus)
    }

    /// Moves the PC after an instruction, or enters the handler of its trap.
    #[inline]
    fn finish<B: Bus + ?Sized>(
        &mut self,
        result: Result<Flow, Trap>,
        (pc, len, fcx): (u32, u32, u32),
        bus: &mut B,
    ) -> Step {
        match result {
            Ok(Flow::Next) => self.regs.pc = pc.wrapping_add(len),
            Ok(Flow::Jump(target)) => {
                self.regs.pc = target;
                if let Some(event) = self.depleted(target, fcx) {
                    return Step::with(1, event);
                }
            }
            Ok(Flow::Wait) => {
                self.regs.pc = pc.wrapping_add(len);
                self.waiting = true;
            }
            Ok(Flow::Debug) => {
                self.regs.pc = pc.wrapping_add(len);
                return Step::with(1, Event::Debug);
            }
            Err(Trap::Hardware { class, tin, next }) => {
                let return_pc = if next { pc.wrapping_add(len) } else { pc };
                return self.trap(class, tin, return_pc, bus);
            }
            Err(other) => return Step::with(0, Event::Unsupported(message(other))),
        }
        Step::DONE
    }

    /// Fetches and executes the instruction at the PC. `len` is set once it is known.
    #[inline]
    fn run<B: Bus + ?Sized>(&mut self, bus: &mut B, len: &mut u32) -> Result<Flow, Trap> {
        let mut env = CoreEnv {
            sys: &mut self.sys,
            bus,
            code: &mut self.code,
        };
        let target = env.code_address(&self.regs, self.regs.pc)?;
        // A hit stays outside of a Result, because the copy through one is measurably slow.
        let insn = match env.code.get(physical(target)) {
            Some(insn) => {
                if insn.len == 4 && env.sys.protected(&self.regs) {
                    // The second half can lie in another protection range.
                    env.code_address(&self.regs, self.regs.pc.wrapping_add(2))?;
                }
                insn
            }
            None => fetch_from_bus(target, &self.regs, &mut env)?,
        };
        *len = insn.len.into();
        match insn.op {
            Op::Fpu(op) if env.sys.fpu_traps() != 0 => {
                let o = &insn.operands;
                let raised = tricore_isa_fpu::raised(op, o, &self.regs);
                if raised >> 8 & env.sys.fpu_traps() != 0 {
                    let source = |n: u8| self.regs.d[usize::from(n & 15)];
                    let sources = [source(o.a), source(o.b), source(o.d)];
                    env.sys.fpu_trap(raised, &self.regs, sources);
                }
            }
            _ => {}
        }
        execute(&insn, &mut self.regs, &mut env)
    }

    /// Value of a register by name: `d4`, `a10`, `sp`, `pc`, or a core register such as `psw`.
    pub fn read_register(&self, name: &str) -> Option<u32> {
        match general(name) {
            Some((bank, n)) => match bank {
                Bank::Data => self.regs.d.get(n).copied(),
                Bank::Address => self.regs.a.get(n).copied(),
            },
            None => self.sys.read(&self.regs, csfr::offset_of(name)?).ok(),
        }
    }
    /// Sets a register by name for a debugger, without regard to ENDINIT. Returns whether the
    /// register exists and can change.
    pub fn write_register(&mut self, name: &str, value: u32) -> bool {
        if let Some((bank, n)) = general(name) {
            let cell = match bank {
                Bank::Data => self.regs.d.get_mut(n),
                Bank::Address => self.regs.a.get_mut(n),
            };
            return cell.map(|c| *c = value).is_some();
        }
        match csfr::offset_of(name).and_then(|o| csfr::at(o).map(|(def, _)| (o, def))) {
            Some((offset, def)) if def.write != 0 => {
                self.sys.store(&mut self.regs, offset, def, value);
                true
            }
            _ => false,
        }
    }

    /// Reads the memory-mapped view of a core register. `offset` counts from 0x10000 of the CPU
    /// block, as for MFCR. The general registers are part of this view.
    pub fn read_csfr(&self, offset: u16) -> Result<u32, BusErrorKind> {
        match mapped(offset) {
            Some((Bank::Data, n)) => Ok(self.regs.d[n]),
            Some((Bank::Address, n)) => Ok(self.regs.a[n]),
            None => self.sys.read(&self.regs, offset),
        }
    }
    /// Writes the memory-mapped view of a core register. `Denied` means that ENDINIT protects
    /// it. The PC of a halted CPU can be written, which is how a CPU starts another one.
    pub fn write_csfr(&mut self, offset: u16, data: u32) -> Result<(), BusErrorKind> {
        match mapped(offset) {
            Some((Bank::Data, n)) => self.regs.d[n] = data,
            Some((Bank::Address, n)) => self.regs.a[n] = data,
            None if offset == csfr::PC && self.halted() => self.regs.pc = data & !1,
            None => return self.sys.write(&mut self.regs, offset, data),
        }
        Ok(())
    }
    /// Reads one of the other registers of the CPU block, by offset in the block.
    pub fn read_sfr(&self, offset: u32) -> Result<u32, BusErrorKind> {
        self.sys.module.read(offset)
    }
    pub fn write_sfr(&mut self, offset: u32, data: u32) -> Result<(), BusErrorKind> {
        self.sys.module.write(offset, data)
    }

    /// The complete state, postcard-encoded.
    pub fn save(&self) -> Result<Vec<u8>, CoreStateError> {
        postcard::to_stdvec(self).map_err(|e| CoreStateError(e.to_string()))
    }
    /// Restores a state of a CPU with the same configuration.
    pub fn load(&mut self, state: &[u8]) -> Result<(), CoreStateError> {
        let core: Core = postcard::from_bytes(state).map_err(|e| CoreStateError(e.to_string()))?;
        if core.sys.config != self.sys.config {
            return Err(CoreStateError("it belongs to another CPU".into()));
        }
        *self = core;
        Ok(())
    }
}

enum Bank {
    Data,
    Address,
}

fn general(name: &str) -> Option<(Bank, usize)> {
    if name.eq_ignore_ascii_case("sp") {
        return Some((Bank::Address, 10));
    }
    let (bank, number) = name.split_at_checked(1)?;
    let n = number.parse().ok().filter(|n| *n < 16)?;
    match bank {
        "d" | "D" => Some((Bank::Data, n)),
        "a" | "A" => Some((Bank::Address, n)),
        _ => None,
    }
}

/// D0 to D15 and A0 to A15 in the memory-mapped view.
fn mapped(offset: u16) -> Option<(Bank, usize)> {
    let n = usize::from(offset & 0x3F) / 4;
    match offset {
        _ if !offset.is_multiple_of(4) => None,
        0xFF00..0xFF40 => Some((Bank::Data, n)),
        0xFF80..0xFFC0 => Some((Bank::Address, n)),
        _ => None,
    }
}

#[cold]
fn fetch_from_bus<B: Bus + ?Sized>(
    target: u32,
    regs: &Regs,
    env: &mut CoreEnv<'_, B>,
) -> Result<Insn, Trap> {
    let mut word = env.fetch(regs, target)?;
    if tricore_isa::length(word) == 4 {
        let upper = env.code_address(regs, regs.pc.wrapping_add(2))?;
        word |= env.fetch(regs, upper)? << 16;
    }
    let insn = decode(word).ok_or(Trap::IOPC)?;
    env.code.insert(physical(target), insn);
    Ok(insn)
}
