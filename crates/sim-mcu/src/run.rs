//! Virtual time: which CPU runs next, and for how long.
use crate::bus::{Cpu, Port};
use crate::cpu::CpuTime;
use crate::system::Notice;
use crate::{Mcu, Observer, Stop};
use sim_kernel::SimTime;
use sim_periph::ResetKind;
use tricore_base::Regs;
use tricore_core::{Event, Step};

/// How far a CPU may run ahead of the others, in picoseconds. Within this time the order of the
/// accesses of two CPUs is not exact.
const QUANTUM: u64 = 100_000;

impl Mcu {
    /// Purpose: Advance the device to `limit`, or to the first reason to stop.
    /// Rationale: Time leaps from one event to the next. Between events the CPU with the earliest
    /// local time runs, never past the next event, so that an event meets every CPU at its time.
    /// Events at one time come before the instructions of that time.
    /// Constraints: With more than one running CPU, one can be ahead by `QUANTUM`. Modules then see
    /// its accesses late by that time at most, except the system timers, which show the local time.
    /// Requirements: None
    /// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
    pub(crate) fn run(
        &mut self,
        limit: SimTime,
        single: Option<usize>,
        observer: &mut dyn Observer,
    ) -> Stop {
        let mut after_event = false;
        loop {
            let settled = self.settle();
            let news = self.notify(observer);
            let failure = self.system.failure.take().or(settled.err());
            if let Some(what) = failure {
                return Stop::Unsupported {
                    core: None,
                    pc: 0,
                    what,
                };
            }
            if (news || after_event) && observer.stop_requested() {
                return Stop::Requested;
            }
            self.update_cpus();
            // A CPU that does not run cannot step. One event is the step then.
            let sleeps = |n: usize| self.system.cpus[n].next == SimTime::MAX;
            if after_event && single.is_some_and(sleeps) {
                return Stop::Stepped;
            }
            after_event = false;
            let (time, cpu) = self.next_cpu(None);
            let event = self.system.scheduler.peek().map(|(key, _)| key.time);
            if let Some(at) = event.filter(|at| *at <= time && *at <= limit) {
                self.system.now = self.system.now.max(at);
                self.system.failure = self.system.event().err();
                after_event = true;
                continue;
            }
            if time >= limit {
                let idle = time == SimTime::MAX && event.is_none();
                if limit != SimTime::MAX {
                    self.system.now = self.system.now.max(limit);
                }
                return if idle { Stop::Idle } else { Stop::Limit };
            }
            let (others, _) = self.next_cpu(Some(cpu));
            let bound = limit
                .min(event.unwrap_or(SimTime::MAX))
                .min(others.after(QUANTUM).unwrap_or(SimTime::MAX));
            if let Some(stop) = self.burst(cpu, bound, single == Some(cpu), observer) {
                return stop;
            }
        }
    }

    /// The CPU with the earliest next instruction, leaving out one.
    fn next_cpu(&self, except: Option<usize>) -> (SimTime, usize) {
        let cpus = self.system.cpus.iter().enumerate();
        cpus.filter(|(n, _)| Some(*n) != except)
            .map(|(n, cpu)| (cpu.next, n))
            .min()
            .unwrap_or((SimTime::MAX, 0))
    }

    /// Applies the waiting effects and resets.
    pub(crate) fn settle(&mut self) -> Result<(), String> {
        loop {
            self.system.settle(&mut self.cores)?;
            match self.system.reset.take() {
                Some((kind, reason)) => self.apply_reset(kind, reason)?,
                None => return Ok(()),
            }
        }
    }

    pub(crate) fn apply_reset(&mut self, kind: ResetKind, reason: String) -> Result<(), String> {
        let pc = self.start_address()?;
        self.restart(kind, pc, reason);
        Ok(())
    }

    /// Resets modules and CPUs.
    pub(crate) fn restart(&mut self, kind: ResetKind, pc: u32, reason: String) {
        for (n, core) in self.cores.iter_mut().enumerate() {
            core.reset(if n == 0 { pc } else { 0 });
            self.system.cpus[n].asleep = false;
            self.system.cpus[n].next = SimTime::MAX;
        }
        self.passed = None;
        self.system.reset_modules(kind);
        let now = self.system.now;
        self.system.notices.push((now, Notice::Reset(reason)));
    }

    /// Gives everything new to the observer. Returns whether there was something.
    fn notify(&mut self, observer: &mut dyn Observer) -> bool {
        if self.system.notices.is_empty() {
            return false;
        }
        let mut notices = std::mem::take(&mut self.system.notices);
        for (time, notice) in notices.drain(..) {
            match notice {
                Notice::Pad(pad, event) => {
                    let name = &self.system.wiring.names[pad.index()];
                    observer.pad_event(time, name, &event);
                }
                Notice::Net(net, state) => {
                    let name = self.system.fabric.nets().net_name(net);
                    observer.net_change(time, name.unwrap_or(""), state);
                }
                Notice::Reset(reason) => observer.reset(time, &reason),
            }
        }
        self.system.notices = notices;
        true
    }

    /// Starts the clock of CPUs that have begun to run, and stops it for the others.
    fn update_cpus(&mut self) {
        for n in 0..self.cores.len() {
            let core = &mut self.cores[n];
            if self.system.cpus[n].asleep && core.attention() && !core.halted() {
                self.system.wake(n);
            }
            let time = &mut self.system.cpus[n];
            let runs = !self.system.held
                && !core.halted()
                && !time.asleep
                && (!core.waiting() || core.attention());
            let Some(clock) = time.clock.filter(|_| runs) else {
                time.next = SimTime::MAX;
                continue;
            };
            let was_idle = time.next == SimTime::MAX;
            if was_idle {
                let tick = CpuTime::tick_at(&clock, self.system.now).max(time.tick);
                if core.waiting() {
                    let idle = tick - time.tick;
                    core.idle(u32::try_from(idle).unwrap_or(u32::MAX));
                }
                time.tick = tick;
            }
            time.next = time.edge();
        }
    }

    /// Runs one CPU up to `bound`, at least for one instruction. Anything that concerns the rest
    /// of the device ends the burst.
    fn burst(
        &mut self,
        n: usize,
        bound: SimTime,
        single: bool,
        observer: &mut dyn Observer,
    ) -> Option<Stop> {
        let clock = self.system.cpus[n].clock?;
        let first = self.system.cpus[n].tick;
        let end = CpuTime::tick_at(&clock, bound).max(first + 1);
        let trace = observer.wants_instructions();
        let inspect = trace || self.breakpoints.has_code();
        // A breakpoint that was just reported does not stop the CPU again.
        let mut passed = self.passed.take_if(|(core, _)| *core == n).map(|p| p.1);
        let view = self.system.views[n];
        let (before, rest) = self.cores.split_at_mut(n);
        let (core, after) = rest.split_first_mut()?;
        self.system.cores_touched = false;
        let mut port = Port {
            system: &mut self.system,
            before,
            after,
            cpu: None,
            watches: &self.breakpoints.watches,
            watched: None,
        };
        let edge = |tick| clock.edge(tick).unwrap_or(SimTime::MAX);
        let (mut tick, mut last, mut executed) = (first, first, 0);
        let mut still: Option<Regs> = None;
        let mut stop = None;
        while tick < end {
            let mut pc = core.regs().pc;
            last = tick;
            if inspect {
                if self.breakpoints.hit(pc, view.global(pc)) && passed.take() != Some(pc) {
                    stop = Some(Stop::Breakpoint { core: n, pc });
                    break;
                }
                if trace {
                    observer.instruction(edge(tick), n, pc);
                }
            }
            port.cpu = Some(Cpu {
                index: n,
                clock,
                tick,
                start: tick,
            });
            /*
             * Purpose: Run as many instructions as possible in one call.
             * Constraints: A trace and breakpoints need a look at each instruction.
             * Requirements: None
             * Plans: 40@plans/20270101_152202_faster-cpu-execution.md
             */
            let step = if inspect || single {
                core.step(&mut port)
            } else {
                let run = core.advance(&mut port, end - tick);
                tick += run.count;
                executed += run.count;
                match run.end {
                    Some(step) => {
                        last = tick;
                        pc = run.pc;
                        step
                    }
                    None if run.count == 0 => core.step(&mut port),
                    None => {
                        last = tick - 1;
                        pc = run.pc;
                        Step {
                            cycles: 0,
                            event: None,
                        }
                    }
                }
            };
            passed = None;
            tick += u64::from(step.cycles);
            if let Some(priority) = core.take_acknowledged() {
                port.system.now = port.system.now.max(edge(last));
                port.system.acknowledge(n, priority);
            } else {
                executed += u64::from(step.cycles);
            }
            match step.event {
                None => {}
                Some(Event::Waiting | Event::Halted) => break,
                Some(Event::Debug) => stop = Some(Stop::Debug { core: n, pc }),
                Some(Event::Trapped { class, tin }) => {
                    observer.trap(edge(last), n, pc, class as u8, tin);
                    if observer.stop_requested() {
                        stop = Some(Stop::Requested);
                    }
                }
                Some(Event::Unsupported(what)) => {
                    let core = Some(n);
                    stop = Some(Stop::Unsupported { core, pc, what });
                }
            }
            if let Some((address, write)) = port.watched {
                stop = Some(Stop::Watchpoint {
                    core: n,
                    pc,
                    address,
                    write,
                });
            }
            if single {
                stop = stop.or(Some(Stop::Stepped));
            }
            let others = !port.system.queue.is_empty() || port.system.cores_touched;
            if stop.is_some() || others || core.waiting() {
                break;
            }
            // A jump to itself that changes no register can only end with an event.
            if core.regs().pc == pc && !trace {
                if still.as_ref() == Some(core.regs()) {
                    let times = u32::try_from(end - tick).unwrap_or(u32::MAX) >> 1;
                    if core.repeat(times) {
                        tick += u64::from(times);
                        executed += u64::from(times);
                    }
                } else {
                    still = Some(core.regs().clone());
                }
            }
        }
        if stop.is_some() || !self.system.queue.is_empty() || self.system.cores_touched {
            self.system.now = self.system.now.max(edge(last));
        }
        let time = &mut self.system.cpus[n];
        time.tick = tick;
        time.instructions += executed;
        time.next = time.edge();
        if stop.is_some() {
            self.system.failure = self.settle().err();
            self.notify(observer);
            self.passed = Some((n, self.cores[n].regs().pc));
        }
        stop
    }
}
