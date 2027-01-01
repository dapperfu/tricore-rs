//! Safety management unit, core domain: alarms, reactions and the fault signaling pin.
mod table;

pub use table::{
    Alarms, TC33X_ALARMS, TC36X_ALARMS, TC37X_ALARMS, TC38X_ALARMS, TC39X_ALARMS, alarm, smu_source,
};

use crate::registers::{Common, RegisterBlock, Write};
use crate::support::{capability, load, save};
use serde::{Deserialize, Serialize};
use sim_kernel::{Rate, SimTime, TickClock};
use sim_nets::{Drive, Logic};
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind,
    StateError, Token,
};
use table::*;
use tricore_memory::{BusError, Width};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum SmuState {
    Start,
    Run,
    Fault,
}

/// Commands of the CMD register.
mod command {
    pub const START: u32 = 0;
    pub const ACTIVATE_FSP: u32 = 1;
    pub const RELEASE_FSP: u32 = 2;
    pub const ACTIVATE_PES: u32 = 3;
    pub const STOP_TIMER: u32 = 4;
    pub const CLEAR_ENABLE: u32 = 5;
    pub const ALARM: u32 = 6;
    pub const ALIVE_TEST: u32 = 7;
}
const ALIVE_START: u32 = 5;
const ALIVE_STOP: u32 = 10;

const ASCE: u32 = 1 << 9;
const EFRST: u32 = 1 << 29;
const UNLOCK: u32 = 0xBC;

/// Bits of AEX. The missed-event flag is 16 above.
mod executed {
    pub const IRQ: u32 = 0;
    pub const CPU_RESET: u32 = 3;
    pub const NMI: u32 = 9;
    pub const RESET: u32 = 10;
    pub const EMERGENCY: u32 = 11;
}

/// Bits of AGC.PES: which action also stops the ports.
const PES_NMI: u32 = 3;
const PES_CPU_RESET: u32 = 4;

/// Event of a logged release. The recovery timers have the tokens 0 and 1.
const RELEASE: Token = Token(2);

const TIMEOUT0: u16 = alarm(10, 16);
const FSP_ACTIVE: u16 = alarm(10, 18);

/// Alarms of each register monitor test, by the bit in RMCTL.
const MONITOR_ALARMS: [&[u16]; 11] = [
    &[alarm(6, 0)],
    &[alarm(6, 1)],
    &[alarm(6, 2)],
    &[alarm(6, 3)],
    &[alarm(6, 4)],
    &[alarm(6, 5)],
    &[alarm(6, 6)],
    &[alarm(6, 7)],
    &[alarm(6, 23)],
    &[alarm(6, 8)],
    &[alarm(6, 24), alarm(6, 25), alarm(10, 20)],
];
const MONITOR_DONE: u16 = alarm(10, 21);

#[derive(Clone, Debug, Serialize, Deserialize)]
struct State {
    machine: SmuState,
    /// The fault signaling protocol shows a fault.
    fault: bool,
    /// Time from which the fault may be released.
    release: SimTime,
    /// A release command waits for that time.
    logged: bool,
    /// Levels at the FSP pins, once the device reports them.
    pins: [Option<bool>; 2],
    driven: [Drive; 2],
    /// Running recovery timers.
    timers: [bool; 2],
    back: Option<Rate>,
}

/// Purpose: Collect alarms and run the configured reactions.
/// Rationale: The SCU owns resets, traps and the port emergency stop, so those reactions leave
/// as triggers with the numbers in [`smu_source`]. Interrupts are service requests.
/// Assumptions: The family manual is not available locally. The state machine, the command
/// results, the missed-event flags, the recovery timer clock and the copy of AG into AD at a
/// reset are general knowledge of the device family, checked against iLLD and its examples.
/// The pin keeps the protocol state over an application reset, because its registers do.
/// Constraints: Only the bi-stable protocol. An alarm input acts on its rising edge.
/// Requirements: None
/// Plans: 80@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: Infineon AURIX TC37x User's Manual Appendix V2.0.0, chapter 15; iLLD IfxSmu.c;
/// code examples SMU_Fault_Signaling_1, SMU_IR_Alarm_1 and SMU_Reset_Alarm_1
#[derive(Clone, Debug)]
pub struct Smu {
    regs: RegisterBlock,
    alarms: &'static Alarms,
    state: State,
}

impl Smu {
    pub fn new(alarms: &'static Alarms) -> Self {
        let common = Common {
            clock: Some(0),
            enable: [Some(0x7FC), None],
        };
        Smu {
            regs: RegisterBlock::new("SMU", TABLE, common),
            alarms,
            state: State {
                machine: SmuState::Start,
                fault: true,
                release: SimTime::ZERO,
                logged: false,
                pins: [None; 2],
                driven: [Drive::Released; 2],
                timers: [false; 2],
                back: Rate::hz(100_000_000),
            },
        }
    }

    pub fn state(&self) -> SmuState {
        self.state.machine
    }

    fn enter(&mut self, machine: SmuState, ctx: &mut Ctx) {
        let before = std::mem::replace(&mut self.state.machine, machine);
        self.regs.set(DBG, machine as u32);
        let run = machine == SmuState::Run;
        if run != (before == SmuState::Run) {
            signal(smu_source::RUN, run, ctx);
        }
    }

    /// Time of `ticks` periods of the slow clock, which PRE1 derives from the back-up clock.
    fn slow_ticks(&self, ticks: u64, now: SimTime) -> SimTime {
        let divider = 2 << (self.regs.get(FSP) & 7);
        self.state
            .back
            .and_then(|r| r.divided_by(divider))
            .and_then(|r| TickClock::new(now, r).edge(ticks).ok())
            .unwrap_or(SimTime::MAX)
    }

    fn command(&mut self, value: u32, ctx: &mut Ctx) {
        let (number, arg) = (value & 0xF, value >> 4 & 0xF);
        let machine = self.state.machine;
        let accepted = match number {
            command::START if machine == SmuState::Start => {
                self.enter(SmuState::Run, ctx);
                true
            }
            command::ACTIVATE_FSP => {
                self.activate_fsp(ctx);
                true
            }
            command::RELEASE_FSP => self.release_fsp(ctx),
            command::ACTIVATE_PES => {
                self.emergency_stop(ctx);
                true
            }
            command::STOP_TIMER => self.stop_timer(arg, ctx),
            command::CLEAR_ENABLE => true,
            command::ALARM if machine != SmuState::Start => {
                self.alarm(alarm(10, arg as u16), ctx);
                true
            }
            command::ALIVE_TEST if machine == SmuState::Start => match arg {
                ALIVE_START | ALIVE_STOP => {
                    signal(smu_source::ALIVE_TEST, arg == ALIVE_START, ctx);
                    true
                }
                _ => false,
            },
            _ => false,
        };
        let enable = if number == command::CLEAR_ENABLE {
            ASCE
        } else {
            0
        };
        let result = u32::from(!accepted) << 8;
        self.regs.assign(STS, 0x3FF, value & 0xFF | result | enable);
    }

    fn activate_fsp(&mut self, ctx: &mut Ctx) {
        if self.state.machine == SmuState::Run {
            let count = self.regs.get(AFCNT);
            self.regs.set(AFCNT, count_up(count, 0, 4, 30));
            self.enter(SmuState::Fault, ctx);
        }
        if self.state.fault {
            return;
        }
        self.state.fault = true;
        let high = u64::from(self.regs.get(FSP) >> 22);
        self.state.release = self.slow_ticks((high << 14 | 0x3FFF) + 1, ctx.now());
        self.update_pins(ctx);
        if self.regs.get(FSP) & 1 << 7 != 0 {
            self.emergency_stop(ctx);
        }
        self.alarm(FSP_ACTIVE, ctx);
    }

    /// Purpose: Release the fault, but not before the minimum fault time has passed.
    /// Rationale: The SMU accepts an earlier command, logs it and executes it at that time.
    /// Assumptions: A further alarm does not withdraw a logged command. A reset does.
    /// Requirements: None
    /// Plans: None
    /// Reference: README of SMU_Fault_Signaling_1_KIT_TC375_LK, AURIX_code_examples
    fn release_fsp(&mut self, ctx: &mut Ctx) -> bool {
        if self.state.machine == SmuState::Fault && self.regs.get(AGC) & EFRST == 0 {
            return false;
        }
        if self.state.fault && ctx.now() < self.state.release {
            self.state.logged = true;
            ctx.schedule(self.state.release, RELEASE);
        } else {
            self.end_fault(ctx);
        }
        true
    }

    fn forget_release(&mut self, ctx: &mut Ctx) {
        if std::mem::take(&mut self.state.logged) {
            ctx.cancel(RELEASE);
        }
    }

    fn end_fault(&mut self, ctx: &mut Ctx) {
        self.state.logged = false;
        self.state.fault = false;
        if self.state.machine == SmuState::Fault {
            self.enter(SmuState::Run, ctx);
        }
        self.update_pins(ctx);
    }

    /// The pins follow the protocol while the SMU controls them through HWEN and HWDIR.
    fn update_pins(&mut self, ctx: &mut Ctx) {
        let pctl = self.regs.get(PCTL);
        // The bi-stable protocol uses FSP0: high without fault, low with fault.
        let on = pctl & 1 << 2 != 0 && pctl & 1 != 0;
        let drive = if on {
            Drive::strong(!self.state.fault)
        } else {
            Drive::Released
        };
        if self.state.driven[0] != drive {
            self.state.driven[0] = drive;
            ctx.output(Smu::FSP0, drive);
        }
        let level = |pin: Option<bool>, own: bool| u32::from(pin.unwrap_or(own));
        let [fsp0, fsp1] = self.state.pins;
        let status = level(fsp0, !self.state.fault) << 10 | level(fsp1, false) << 11;
        self.regs.assign(STS, 3 << 10, status);
    }

    /// Notes an executed reaction, or a missed event when software has not cleared the last.
    fn executed(&mut self, bit: u32) {
        let old = self.regs.get(AEX) >> bit & 1;
        let flag = 1 << (bit + 16 * old);
        self.regs.assign(AEX, flag, flag);
    }

    fn emergency_stop(&mut self, ctx: &mut Ctx) {
        self.executed(executed::EMERGENCY);
        pulse(smu_source::EMERGENCY_STOP, ctx);
    }

    /// An alarm event.
    fn alarm(&mut self, number: u16, ctx: &mut Ctx) {
        let (group, mask) = (u32::from(number / 32), 1 << (number % 32));
        let present = self.alarms.get(group as usize).copied().unwrap_or(0);
        if present & mask == 0 {
            return;
        }
        let status = AG + group * 4;
        let again = self.regs.get(status) & mask != 0;
        self.regs.assign(status, mask, mask);
        if self.state.machine == SmuState::Start && !always_active(number) {
            return;
        }
        if again {
            return self.recover(number, true, ctx);
        }
        let count = self.regs.get(AFCNT);
        self.regs.set(AFCNT, count_up(count, 4, 12, 31));
        let flag = |i: u32| u32::from(self.regs.get(AGCF + group * 12 + i * 4) & mask != 0);
        let action = flag(0) | flag(1) << 1 | flag(2) << 2;
        self.recover(number, false, ctx);
        self.react(action, ctx);
        if self.regs.get(AGFSP + group * 4) & mask != 0 {
            self.activate_fsp(ctx);
        }
    }

    fn react(&mut self, action: u32, ctx: &mut Ctx) {
        let agc = self.regs.get(AGC);
        let stops = |bit: u32| agc >> (24 + bit) & 1 != 0;
        let stop = match action {
            2..=4 => {
                let set = action - 2;
                let lines = agc >> (set * 4) & 7;
                for line in (0..3).filter(|l| lines >> l & 1 != 0) {
                    self.executed(executed::IRQ + line);
                    ctx.service(IrqLine(line as u16));
                }
                stops(set)
            }
            5 => {
                self.executed(executed::NMI);
                pulse(smu_source::NMI, ctx);
                stops(PES_NMI)
            }
            6 => {
                self.executed(executed::RESET);
                pulse(smu_source::RESET, ctx);
                false
            }
            7 => {
                for cpu in (0..6).filter(|c| agc >> (16 + c) & 1 != 0) {
                    self.executed(executed::CPU_RESET + cpu);
                }
                ctx.unsupported("SMU: a CPU reset as the reaction to an alarm");
                stops(PES_CPU_RESET)
            }
            _ => false,
        };
        if stop {
            self.emergency_stop(ctx);
        }
    }

    /// Starts the recovery timers that the alarm is assigned to. A repeated event while the
    /// timer runs is a missed event.
    fn recover(&mut self, number: u16, again: bool, ctx: &mut Ctx) {
        let rtc = self.regs.get(RTC);
        for timer in 0..2_u32 {
            let assigned = |register: u32| {
                let v = self.regs.get(RTAC + register * 4);
                [v, v >> 16].map(|f| alarm((f & 0xF) as u16, (f >> 4 & 0x1F) as u16))
            };
            let fits = (timer * 2..timer * 2 + 2).any(|r| assigned(r).contains(&number));
            if rtc >> timer & 1 == 0 || !fits {
                continue;
            }
            let Some(running) = self.state.timers.get_mut(timer as usize) else {
                continue;
            };
            if *running {
                let missed = 1 << (17 + 2 * timer);
                self.regs.assign(STS, missed, missed);
            } else if !again {
                *running = true;
                let at = self.slow_ticks(u64::from(rtc >> 8), ctx.now());
                ctx.schedule(at, Token(timer));
                let flag = 1 << (16 + 2 * timer);
                self.regs.assign(STS, flag, flag);
            }
        }
    }

    fn stop_timer(&mut self, timer: u32, ctx: &mut Ctx) -> bool {
        let Some(running) = self.state.timers.get_mut(timer as usize) else {
            return false;
        };
        let was = std::mem::take(running);
        if was {
            ctx.cancel(Token(timer));
            self.regs.assign(STS, 1 << (16 + 2 * timer), 0);
        }
        was
    }

    fn write_status(&mut self, w: Write) {
        let armed = self.regs.get(STS) & ASCE != 0;
        let present = self.alarms.get(w.index as usize).copied().unwrap_or(0);
        if armed {
            self.regs.assign(STS, ASCE, 0);
            self.regs.assign(w.offset, w.value, 0);
        } else if self.state.machine == SmuState::Start {
            let set = w.value & present;
            self.regs.assign(w.offset, set, set);
        }
    }

    /// The register monitor test ends at once and finds no fault.
    fn monitor(&mut self, started: u32, ctx: &mut Ctx) {
        for (bit, alarms) in MONITOR_ALARMS.iter().enumerate() {
            if started >> bit & 1 != 0 {
                self.regs.assign(RMSTS, 1 << bit, 1 << bit);
                for number in alarms.iter().chain(&[MONITOR_DONE]) {
                    self.alarm(*number, ctx);
                }
            }
        }
    }

    /// Whether KEYS protects this register from a write at the moment.
    fn locked(&self, offset: u32) -> bool {
        let keys = self.regs.get(KEYS);
        let forever = keys >> 8 & 0xFF == 0xFF;
        match offset {
            KEYS => forever,
            FSP | AGC | RTC | PCTL | RMCTL | RTAC..AEX | AGCF..AG => {
                forever || keys & 0xFF != UNLOCK
            }
            _ => false,
        }
    }
}

/// Names of the signals as in the pad tables. `FSP_STS` takes the level at the pin.
impl Smu {
    pub const FSP0: Port = Port(0);
    pub const FSP1: Port = Port(1);
    pub const FSP_STS0: Port = Port(2);
    pub const FSP_STS1: Port = Port(3);
}

/// The time-outs of the watchdogs and of the recovery timers have their reaction before software
/// starts the state machine too.
fn always_active(number: u16) -> bool {
    (alarm(8, 10)..=alarm(8, 17)).contains(&number) || (TIMEOUT0..=TIMEOUT0 + 1).contains(&number)
}

/// Increments a counter field. At its end it stays and sets the overflow flag.
fn count_up(value: u32, low: u32, bits: u32, overflow: u32) -> u32 {
    let field = ((1 << bits) - 1) << low;
    if value & field == field {
        value | 1 << overflow
    } else {
        value + (1 << low)
    }
}

fn signal(source: u16, level: bool, ctx: &mut Ctx) {
    ctx.push(Effect::Trigger { source, level });
}
fn pulse(source: u16, ctx: &mut Ctx) {
    signal(source, true, ctx);
    signal(source, false, ctx);
}

impl Peripheral for Smu {
    fn port(&self, name: &str) -> Option<Port> {
        match name {
            "FSP0" => Some(Smu::FSP0),
            "FSP1" => Some(Smu::FSP1),
            "FSP_STS0" => Some(Smu::FSP_STS0),
            "FSP_STS1" => Some(Smu::FSP_STS1),
            _ => None,
        }
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        match name {
            "SR0" => Some(IrqLine(0)),
            "SR1" => Some(IrqLine(1)),
            "SR2" => Some(IrqLine(2)),
            _ => None,
        }
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Back]
    }
    /// A new rate counts from the next start of a timer.
    fn clock_changed(&mut self, clock: Clock, rate: Option<Rate>, _ctx: &mut Ctx) {
        if clock == Clock::Back {
            self.state.back = rate;
        }
    }

    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        for timer in 0..2 {
            self.stop_timer(timer, ctx);
        }
        self.forget_release(ctx);
        let status: Vec<u32> = (0..GROUPS).map(|g| self.regs.get(AG + g * 4)).collect();
        self.regs.reset(kind);
        if kind == ResetKind::PowerOn {
            self.state.fault = true;
            self.state.release = SimTime::ZERO;
        } else {
            for (at, value) in (AD..).step_by(4).zip(status) {
                self.regs.set(at, value);
            }
        }
        self.enter(SmuState::Start, ctx);
        self.update_pins(ctx);
    }

    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        self.regs.read(offset, width, ctx.requester())
    }

    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        if self.locked(offset) {
            // The protection of the bus interface still applies. The write itself is lost.
            return match self.regs.check(offset, width, data, ctx.requester()) {
                Err(e) if e.kind == tricore_memory::BusErrorKind::Denied => Err(e),
                _ => Ok(()),
            };
        }
        let before = self.regs.get(offset);
        let w = self.regs.write(offset, width, data, ctx.requester())?;
        match w.offset {
            CMD => self.command(w.value, ctx),
            PCTL => self.update_pins(ctx),
            AEXCLR => self.regs.assign(AEX, w.value, 0),
            AG..AD => self.write_status(w),
            RMCTL => self.monitor(w.value & !before, ctx),
            RMEF | RMSTS => self.regs.assign(w.offset, !w.value, 0),
            _ => {}
        }
        Ok(())
    }

    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        self.regs.peek(offset, width)
    }
    /// Changes come from events, alarms and pins.
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }

    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        if token == RELEASE {
            if self.state.logged {
                self.end_fault(ctx);
            }
        } else if self.stop_timer(token.0, ctx) {
            self.alarm(TIMEOUT0 + token.0 as u16, ctx);
        }
    }

    fn input(&mut self, port: Port, level: Logic, ctx: &mut Ctx) {
        let pin = port.0.checked_sub(Smu::FSP_STS0.0).map(usize::from);
        if let Some(pin) = pin.and_then(|n| self.state.pins.get_mut(n)) {
            // An undefined level keeps the last one.
            *pin = level.known().or(*pin);
            self.update_pins(ctx);
        }
    }

    fn trigger(&mut self, sink: u16, level: bool, ctx: &mut Ctx) {
        if level {
            self.alarm(sink, ctx);
        }
    }

    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::*;
        vec![
            capability(
                "SMU alarms, commands and the START, RUN and FAULT states",
                Modeled,
                "agrees with iLLD and its examples. Command results in unusual states are \
                 general knowledge: the family manual is not available locally",
            ),
            capability(
                "SMU interrupt, NMI, reset and emergency stop reactions",
                Modeled,
                "NMI, reset and emergency stop are triggers to the SCU",
            ),
            capability(
                "SMU CPU reset reaction",
                Unsupported,
                "the alarm stops the simulation",
            ),
            capability(
                "SMU fault signaling protocol",
                Partial,
                "bi-stable on FSP0 with the minimum fault time, which also delays an early release. FSP1 is not driven. Dual-rail \
                 and time-switching protocols are unsupported",
            ),
            capability(
                "SMU recovery timers",
                Partial,
                "RTD counts the clock after PRE1. A watchdog time-out resets the device by default \
                 through them, but the time until then is assumed: the reset values of RTC and RTAC \
                 have no local source",
            ),
            capability(
                "SMU register monitor and alive test",
                Partial,
                "the monitor test ends at once. The alive test sends a trigger for the standby \
                 part",
            ),
            capability(
                "SMU alarm sources",
                Partial,
                "software, watchdogs, the emergency stop pin, errors on the peripheral bus, and \
                 the recovery timers, fault pin and register monitor of the SMU. The ERU alarms \
                 ALM8[6] to [9] and [26] to [29] and those of ENDINIT time-outs, clocks, memories, \
                 supplies and temperature never occur",
            ),
            capability("SMU_OCS", Unsupported, "debug suspend and trigger output"),
        ]
    }

    fn save(&self) -> Vec<u8> {
        save(&self.regs, &self.state)
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        self.state = load(&mut self.regs, state)?;
        Ok(())
    }
}
