use super::array::*;
use super::command::{Command, Decoder, Step};
use super::table::*;
use crate::registers::{Common, RegisterBlock, Write};
use crate::support::{capability, denied, load, save, unsupported};
use serde::{Deserialize, Serialize};
use sim_kernel::SimTime;
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind,
    StateError, Token,
};
use std::collections::VecDeque;
use tricore_memory::{Access, BusError, Width};

/// End of the running operation.
const END: Token = Token(0);
/// A requested suspend takes effect.
const SUSPENDED: Token = Token(1);

const HOST: IrqLine = IrqLine(0);
const FSI: IrqLine = IrqLine(1);

const DFPAGE: u32 = 1 << 20;
const PFPAGE: u32 = 1 << 21;
const PROG: u32 = 1;
const ERASE: u32 = 1 << 1;

/// Bits of HF_ERRSR, HF_EER and HF_CLRE.
mod error {
    pub const OPER: u32 = 1;
    pub const SQER: u32 = 1 << 1;
    pub const PROER: u32 = 1 << 2;
    pub const PVER: u32 = 1 << 3;
    pub const EVER: u32 = 1 << 4;
    pub const CLEARABLE: u32 = 0x3E;
}
const EOBM: u32 = 1 << 31;

const SPND: u32 = 1 << 16;
const SUSPEND_ERR: u32 = 1 << 17;

/// An error that the next operation of the fitting kind reports, for fault injection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FlashFault {
    /// OPER of any operation. The addressed range loses its content.
    Operation,
    /// PVER after programming.
    ProgramVerify,
    /// EVER after an erase.
    EraseVerify,
}

/// Number of wrong bits in a read of data flash 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataError {
    Single,
    Double,
    Triple,
    Multiple,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    Program { once: bool },
    Erase,
    Verify,
}

/// What a command asks for, before the checks.
struct Job {
    kind: Kind,
    addr: u32,
    len: u32,
    data: Vec<u8>,
    microseconds: u32,
    /// False for a single page, which a suspend request lets finish.
    can_suspend: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Operation {
    kind: Kind,
    addr: u32,
    len: u32,
    data: Vec<u8>,
    busy: u32,
    can_suspend: bool,
    left: u64,
    ends: SimTime,
}

impl Operation {
    fn overlaps(&self, addr: u32, len: u32) -> bool {
        addr < self.addr + self.len && self.addr < addr + len
    }
    fn request(&self) -> ArrayRequest {
        let (addr, len) = (self.addr, self.len);
        match self.kind {
            Kind::Program { once } => ArrayRequest::Program {
                addr,
                data: self.data.clone(),
                once,
            },
            Kind::Erase => ArrayRequest::Erase { addr, len },
            Kind::Verify => ArrayRequest::VerifyErased { addr, len },
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct State {
    decoder: Decoder,
    /// The page assembly buffer.
    buffer: Vec<u8>,
    running: Option<Operation>,
    /// The array has the request of the running operation.
    asked: bool,
    suspended: Option<Operation>,
    faults: VecDeque<FlashFault>,
    /// A wrong password blocks further attempts until the next application reset.
    password_failed: bool,
}

/// Purpose: Run the flash commands of the host interface with their times and errors.
/// Rationale: The content of the flash belongs to the device. This model sends it array
/// requests, so that one memory serves the loader, the bus and the flash commands.
/// Assumptions: The family manual is not available locally. The driver iLLD, its examples, the
/// register overview and the data sheet fix the sequences, the times and most flags. These
/// rules come from general knowledge of the device family: program flash commands need the
/// open safety ENDINIT and else set PROER, a command during an operation sets SQER, a physical
/// sector has 1 MB, and a wrong cycle leaves the page mode unchanged.
/// Constraints: The model starts where the startup software ends, so no bank is busy after a
/// reset. HF_PWAIT and HF_DWAIT read 0 until software or the device sets them, because their
/// reset values have no local source.
/// Requirements: None
/// Plans: 80@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: Infineon AURIX TC37x User's Manual Appendix V2.0.0, 6.3; TC37x AA-Step Data
/// Sheet V1.1, table 3-65; iLLD IfxFlash.h
#[derive(Clone, Debug)]
pub struct Dmu {
    regs: RegisterBlock,
    banks: &'static [Bank],
    timing: Timing,
    /// Register values from the user configuration blocks. They survive every reset.
    installed: Vec<(u32, u32)>,
    passwords: Vec<(u32, [u32; 8])>,
    state: State,
}

impl Dmu {
    pub fn new(banks: &'static [Bank], timing: Timing) -> Self {
        let common = Common {
            clock: None,
            enable: [Some(0xFC), None],
        };
        Dmu {
            regs: RegisterBlock::new("DMU", TABLE, common),
            banks,
            timing,
            installed: Vec::new(),
            passwords: Vec::new(),
            state: State::default(),
        }
    }

    /// Sets a register that hardware loads from a user configuration block: HF_CONFIRM,
    /// HF_PROCON, HP_PROCON, HP_ECPRIO and SP_PROCONHSM. Returns false for other offsets.
    pub fn install(&mut self, offset: u32, value: u32) -> bool {
        let known = (CONFIRM..CONFIRM + 12).contains(&offset)
            || offset == PROCONUSR
            || (0x80..=PROCONDBG).contains(&offset)
            || (BANKS..self.bank_end()).contains(&offset)
            || (HSM_CONFIG..HSM_CONFIG_END).contains(&offset);
        if known && self.regs.peek(offset, Width::Word).is_some() {
            self.regs.set(offset, value);
            self.installed.push((offset, value));
            return true;
        }
        false
    }
    /// Sets the password of a user configuration block, by the number that the command uses.
    pub fn set_password(&mut self, block: u32, password: [u32; 8]) {
        self.passwords.retain(|p| p.0 != block);
        self.passwords.push((block, password));
    }
    /// Makes the next operation fail. Several calls queue up.
    pub fn inject(&mut self, fault: FlashFault) {
        self.state.faults.push_back(fault);
    }

    /// Whether the bank at this address serves reads. A read of a busy bank is a bus error.
    pub fn readable(&self, addr: u32) -> bool {
        let busy = self.regs.get(STATUS);
        self.bank(addr).is_none_or(|b| busy >> b.busy_bit & 1 == 0)
    }

    /// Records an ECC error that the device found in a read of data flash 0. Returns true if
    /// the read must end with a bus error.
    pub fn data_error(&mut self, error: DataError) -> bool {
        let bit = 1 << error as u32;
        self.regs.assign(ECCS, 0x28F, bit | 0x80);
        let all = (bit | 0x80) << 16;
        self.regs.assign(ECCS, all, all);
        let traps_off = self.regs.get(ECCC) >> 30 == 3;
        error == DataError::Multiple && !traps_off
    }

    /// A write to the data flash range. The offset counts from 0xAF000000.
    pub fn command(
        &mut self,
        offset: u32,
        width: Width,
        data: u64,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        match self.state.decoder.take(offset, width, data) {
            Step::More => {}
            Step::Wrong => self.raise(error::SQER, ctx),
            Step::Ready(command) => {
                if let Err(what) = self.execute(command, ctx) {
                    let what = format!("flash command: {what}");
                    return Err(unsupported(offset, Access::Write, width, what));
                }
            }
        }
        Ok(())
    }

    fn bank_end(&self) -> u32 {
        let programs = self.banks.iter().filter(|b| b.busy_bit >= 2).count() as u32;
        BANKS + programs * BANK_STRIDE
    }

    fn bank(&self, addr: u32) -> Option<&'static Bank> {
        let addr = nominal(addr);
        self.banks
            .iter()
            .find(|b| addr.wrapping_sub(b.start) < b.size)
    }

    fn raise(&mut self, flags: u32, ctx: &mut Ctx) {
        self.regs.assign(ERRSR, flags, flags);
        if self.regs.get(EER) & flags != 0 {
            ctx.service(HOST);
        }
    }

    fn execute(&mut self, command: Command, ctx: &mut Ctx) -> Result<(), &'static str> {
        match command {
            Command::ResetToRead => self.leave_page_mode(),
            Command::ClearStatus => {
                self.regs.set(ERRSR, 0);
                self.regs.set(OPERATION, 0);
            }
            Command::ResumeProtection => self.regs.set(PROTECT, 0),
            Command::EnterPageMode(program) => {
                self.leave_page_mode();
                let mode = if program { PFPAGE } else { DFPAGE };
                self.regs.assign(STATUS, mode, mode);
            }
            Command::LoadPage(data) => self.load_page(data, ctx),
            Command::Write { addr, burst, once } => {
                return self.write_pages(addr, burst, once, ctx);
            }
            Command::Erase { addr, sectors } => {
                return self.sectors(Kind::Erase, addr, sectors, ctx);
            }
            Command::VerifySectors { addr, sectors } => {
                return self.sectors(Kind::Verify, addr, sectors, ctx);
            }
            Command::VerifyPage(addr) => return self.verify(addr, Technology::page, ctx),
            Command::VerifyWordline(addr) => return self.verify(addr, Technology::wordline, ctx),
            Command::ResumeErase { addr, sectors } => self.resume(addr, sectors, ctx),
            Command::DisableProtection { block, password } => {
                return self.disable_protection(block, password, ctx);
            }
            Command::Unmodeled(what) => return Err(what),
        }
        Ok(())
    }

    fn page_mode(&self) -> Option<Technology> {
        let status = self.regs.get(STATUS);
        if status & PFPAGE != 0 {
            Some(Technology::Program)
        } else if status & DFPAGE != 0 {
            Some(Technology::Data)
        } else {
            None
        }
    }
    fn leave_page_mode(&mut self) {
        self.regs.assign(STATUS, PFPAGE | DFPAGE, 0);
        self.state.buffer.clear();
    }

    fn load_page(&mut self, data: u64, ctx: &mut Ctx) {
        let room = self.page_mode().map_or(0, Technology::burst) as usize;
        if self.state.buffer.len() + 8 > room {
            return self.raise(error::SQER, ctx);
        }
        self.state.buffer.extend(data.to_le_bytes());
    }

    fn write_pages(
        &mut self,
        addr: u32,
        burst: bool,
        once: bool,
        ctx: &mut Ctx,
    ) -> Result<(), &'static str> {
        let bank = self.target(addr)?.filter(|b| {
            self.page_mode() == Some(b.technology)
                && (b.technology == Technology::Program || !(burst && once))
        });
        let Some(bank) = bank else {
            self.raise(error::SQER, ctx);
            return Ok(());
        };
        let technology = bank.technology;
        let len = if burst {
            technology.burst()
        } else {
            technology.page()
        };
        let loaded = self.state.buffer.len() as u32;
        if !addr.is_multiple_of(len) || loaded > len {
            self.raise(error::SQER, ctx);
            return Ok(());
        }
        if loaded < len {
            return Err("write of a page buffer that is not full");
        }
        let times = self.timing.of(technology);
        let time = if burst { times.burst } else { times.page } + if once { times.once } else { 0 };
        let data = std::mem::take(&mut self.state.buffer);
        self.leave_page_mode();
        let kind = Kind::Program { once };
        let job = Job {
            kind,
            addr,
            len,
            data,
            microseconds: time,
            can_suspend: burst,
        };
        self.start(bank, job, ctx);
        Ok(())
    }

    /// The bank of a command address. Ranges with rules of their own are refused.
    fn target(&self, addr: u32) -> Result<Option<&'static Bank>, &'static str> {
        match nominal(addr) {
            0xAF40_0000..=0xAF40_5FFF => Err("operation on a user configuration block"),
            0xAF80_0000..=0xAF80_FFFF => Err("operation on the configuration sector"),
            _ => Ok(self.bank(addr)),
        }
    }

    fn sectors(
        &mut self,
        kind: Kind,
        addr: u32,
        sectors: u32,
        ctx: &mut Ctx,
    ) -> Result<(), &'static str> {
        let range = self.target(addr)?.and_then(|b| {
            let size = b.technology.sector();
            let len = sectors.checked_mul(size)?;
            (addr.is_multiple_of(size) && b.accepts(nominal(addr), len)).then_some((b, len))
        });
        let Some((bank, len)) = range else {
            self.raise(error::SQER, ctx);
            return Ok(());
        };
        let times = self.timing.of(bank.technology);
        let time = match kind {
            Kind::Erase => times.erase,
            _ => times.verify_sector.saturating_mul(sectors),
        };
        let job = Job {
            kind,
            addr,
            len,
            data: Vec::new(),
            microseconds: time,
            can_suspend: true,
        };
        self.start(bank, job, ctx);
        Ok(())
    }

    fn verify(
        &mut self,
        addr: u32,
        unit: fn(Technology) -> u32,
        ctx: &mut Ctx,
    ) -> Result<(), &'static str> {
        let bank = self
            .target(addr)?
            .filter(|b| addr.is_multiple_of(unit(b.technology)));
        let Some(bank) = bank else {
            self.raise(error::SQER, ctx);
            return Ok(());
        };
        let len = unit(bank.technology);
        let times = self.timing.of(bank.technology);
        let time = if len == bank.technology.page() {
            times.verify_page
        } else {
            times.verify_wordline
        };
        let job = Job {
            kind: Kind::Verify,
            addr,
            len,
            data: Vec::new(),
            microseconds: time,
            can_suspend: true,
        };
        self.start(bank, job, ctx);
        Ok(())
    }

    fn start(&mut self, bank: &Bank, job: Job, ctx: &mut Ctx) {
        let (kind, addr, len) = (job.kind, nominal(job.addr), job.len);
        let collides = self
            .state
            .suspended
            .as_ref()
            .is_some_and(|s| kind == Kind::Erase || s.overlaps(addr, len));
        if self.state.running.is_some() || self.asleep() || collides {
            return self.raise(error::SQER, ctx);
        }
        if kind != Kind::Verify {
            let open = bank.technology == Technology::Data || ctx.requester().safety_open;
            if !open || self.protected(kind, bank, addr, len) {
                return self.raise(error::PROER, ctx);
            }
        }
        let flag = match kind {
            Kind::Program { .. } => PROG,
            Kind::Erase => ERASE,
            Kind::Verify => 0,
        };
        self.regs.assign(OPERATION, flag, flag);
        let operation = Operation {
            kind,
            addr,
            len,
            data: job.data,
            busy: 1 << bank.busy_bit,
            can_suspend: job.can_suspend,
            left: u64::from(job.microseconds) * 1_000_000,
            ends: SimTime::ZERO,
        };
        self.run(operation, ctx);
    }

    fn run(&mut self, mut operation: Operation, ctx: &mut Ctx) {
        operation.ends = ctx.now().after(operation.left).unwrap_or(SimTime::MAX);
        ctx.schedule(operation.ends, END);
        self.state.running = Some(operation);
        self.refresh();
    }

    /// Sector protection from the configuration blocks.
    fn protected(&self, kind: Kind, bank: &Bank, addr: u32, len: u32) -> bool {
        let disabled = self.regs.get(PROTECT);
        if bank.technology == Technology::Data {
            return bank.busy_bit == 0
                && self.regs.get(PROCONDF) & 1 != 0
                && disabled & 1 << 1 == 0;
        }
        let number = bank.busy_bit - 2;
        let size = bank.technology.sector();
        let set = |base: u32, sector: u32| {
            let at = base + number * BANK_STRIDE + sector / 32 * 4;
            self.regs.get(at) >> (sector % 32) & 1 != 0
        };
        let open = disabled & (1 | 1 << (8 + number)) != 0;
        let first = (addr - bank.start) / size;
        let last = (addr - bank.start + len - 1) / size;
        (first..=last).any(|s| {
            set(PROCON_OTP, s)
                || !open && set(PROCON_P, s)
                || set(PROCON_WOP, s) && kind != Kind::Program { once: true }
        })
    }

    fn disable_protection(
        &mut self,
        block: u32,
        password: [u32; 8],
        ctx: &mut Ctx,
    ) -> Result<(), &'static str> {
        // The program flash block opens all banks.
        let flags = match block {
            15 => 1 << 24,
            16 => 1 | self.bank_flags(),
            17 => 1 << 1,
            18 => 1 << 2,
            _ => return Err("disable protection of this configuration block"),
        };
        let Some(known) = self.passwords.iter().find(|p| p.0 == block) else {
            return Err("disable protection without a password from the device");
        };
        if self.state.password_failed || known.1 != password {
            self.state.password_failed = true;
            self.raise(error::PROER, ctx);
        } else {
            self.regs.assign(PROTECT, flags, flags);
        }
        Ok(())
    }
    fn bank_flags(&self) -> u32 {
        self.banks
            .iter()
            .filter(|b| b.busy_bit >= 2)
            .fold(0, |all, b| all | 1 << (b.busy_bit + 6))
    }

    fn resume(&mut self, addr: u32, sectors: u32, ctx: &mut Ctx) {
        let same = self.state.running.is_none()
            && self.state.suspended.as_ref().is_some_and(|s| {
                let size = self
                    .bank(s.addr)
                    .map_or(0, |b| u64::from(b.technology.sector()));
                s.addr == nominal(addr) && u64::from(s.len) == size * u64::from(sectors)
            });
        if !same {
            return self.raise(error::SQER, ctx);
        }
        if let Some(operation) = self.state.suspended.take() {
            self.regs.assign(SUSPEND, SPND, 0);
            self.run(operation, ctx);
        }
    }

    fn request_suspend(&mut self, ctx: &mut Ctx) {
        if self.state.suspended.is_some() {
            return self.regs.assign(SUSPEND, SUSPEND_ERR, SUSPEND_ERR);
        }
        let Some(operation) = &self.state.running else {
            return;
        };
        self.regs.assign(SUSPEND, 1, 1);
        if operation.can_suspend {
            let at = ctx.now().after(u64::from(self.timing.suspend) * 1_000_000);
            ctx.schedule(at.unwrap_or(SimTime::MAX), SUSPENDED);
        }
    }

    fn suspend(&mut self, ctx: &mut Ctx) {
        if self.state.asked {
            return;
        }
        let Some(mut operation) = self.state.running.take() else {
            return;
        };
        ctx.cancel(END);
        operation.left = operation.ends.since(ctx.now()).unwrap_or(0);
        self.state.suspended = Some(operation);
        self.regs.assign(SUSPEND, 1 | SPND, SPND);
        self.end_of_busy(ctx);
    }

    fn end_of_busy(&mut self, ctx: &mut Ctx) {
        self.refresh();
        if self.regs.get(EER) & EOBM != 0 {
            ctx.service(HOST);
        }
    }

    /// The operation time is over. The array does the work now.
    fn complete(&mut self, ctx: &mut Ctx) {
        let Some(operation) = &self.state.running else {
            return;
        };
        let request = operation.request();
        if self.state.faults.front() == Some(&FlashFault::Operation) {
            self.state.faults.pop_front();
            if operation.kind != Kind::Verify {
                spoil(operation, ctx);
            }
            return self.finish(error::OPER, ctx);
        }
        self.state.asked = true;
        ask(&request, ctx);
    }

    fn finish(&mut self, errors: u32, ctx: &mut Ctx) {
        self.state.asked = false;
        self.state.running = None;
        if self.regs.get(SUSPEND) & 1 != 0 {
            self.regs.assign(SUSPEND, 1, 0);
            ctx.cancel(SUSPENDED);
        }
        if errors != 0 {
            self.raise(errors, ctx);
        }
        self.end_of_busy(ctx);
    }

    fn asleep(&self) -> bool {
        self.regs.get(PSTATUS) & 1 != 0
    }

    /// Derives the busy flags and the sleep state.
    fn refresh(&mut self) {
        let sleep = self.regs.get(PCONTROL) & 3 == 3 && self.state.running.is_none();
        self.regs.assign(PSTATUS, 1, sleep.into());
        let busy = match &self.state.running {
            Some(operation) => operation.busy,
            None if sleep => self.banks.iter().fold(0, |all, b| all | 1 << b.busy_bit),
            None => 0,
        };
        self.regs.assign(STATUS, 0xFF, busy);
    }

    fn written(&mut self, w: Write, ctx: &mut Ctx) {
        let value = w.value;
        match w.offset {
            CONTROL => {
                let clear = (value >> 16) & (PROG | ERASE);
                self.regs.assign(OPERATION, clear, 0);
            }
            CLRE => self.regs.assign(ERRSR, value & error::CLEARABLE, 0),
            ECCC if value & 3 == 3 => {
                self.regs.set(ECCS, 0);
                self.regs.set(ECCR, 0);
            }
            PCONTROL => {
                for (shift, flag) in [(8, 1 << 1), (10, 1 << 2)] {
                    if w.mask >> shift & 3 == 3 {
                        let on = if value >> shift & 3 == 3 { flag } else { 0 };
                        self.regs.assign(PSTATUS, flag, on);
                    }
                }
                self.refresh();
            }
            SUSPEND => {
                if value & 2 != 0 {
                    self.regs.assign(SUSPEND, SPND | SUSPEND_ERR, 0);
                }
                if value & 1 != 0 {
                    self.request_suspend(ctx);
                }
            }
            _ => {}
        }
    }
}

/// Program flash also answers at segment 8.
fn nominal(addr: u32) -> u32 {
    if addr >> 28 == 8 {
        addr | 0x2000_0000
    } else {
        addr
    }
}

fn ask(request: &ArrayRequest, ctx: &mut Ctx) {
    ctx.push(Effect::Frame {
        channel: ARRAY_CHANNEL,
        bytes: request.encode(),
    });
}

fn spoil(operation: &Operation, ctx: &mut Ctx) {
    let (addr, len) = (operation.addr, operation.len);
    ask(&ArrayRequest::Spoil { addr, len }, ctx);
}

impl Peripheral for Dmu {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        match name {
            "HOST_INT" => Some(HOST),
            "FSI_INT" => Some(FSI),
            _ => None,
        }
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Fsi]
    }

    fn reset(&mut self, kind: ResetKind, ctx: &mut Ctx) {
        ctx.cancel(END);
        ctx.cancel(SUSPENDED);
        for operation in [self.state.running.take(), self.state.suspended.take()]
            .iter()
            .flatten()
            .filter(|o| o.kind != Kind::Verify)
        {
            spoil(operation, ctx);
        }
        self.regs.reset(kind);
        self.state = State {
            faults: std::mem::take(&mut self.state.faults),
            ..State::default()
        };
        for (offset, value) in &self.installed {
            self.regs.set(*offset, *value);
        }
    }

    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        if (self.bank_end()..BANKS + 6 * BANK_STRIDE).contains(&offset) {
            return Err(denied(offset, Access::Read, width));
        }
        self.regs.read(offset, width, ctx.requester())
    }

    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        let w = self.regs.write(offset, width, data, ctx.requester())?;
        self.written(w, ctx);
        Ok(())
    }

    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        self.regs.peek(offset, width)
    }
    /// Status changes come from events and array replies.
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }

    fn event(&mut self, token: Token, ctx: &mut Ctx) {
        match token {
            END => self.complete(ctx),
            SUSPENDED => self.suspend(ctx),
            _ => {}
        }
    }

    fn frame(&mut self, channel: u16, bytes: &[u8], ctx: &mut Ctx) {
        if channel != ARRAY_CHANNEL || !self.state.asked {
            return;
        }
        let Some(operation) = &self.state.running else {
            return;
        };
        let kind = operation.kind;
        let mut errors = match (ArrayReply::decode(bytes), kind) {
            (Some(ArrayReply::Done), _) => 0,
            (Some(ArrayReply::NotErased), Kind::Program { .. }) => error::PVER | error::EVER,
            (Some(ArrayReply::NotErased), _) => error::EVER,
            _ => error::OPER,
        };
        let verify = match (self.state.faults.front(), kind) {
            (Some(FlashFault::ProgramVerify), Kind::Program { .. }) => error::PVER,
            (Some(FlashFault::EraseVerify), Kind::Erase) => error::EVER,
            _ => 0,
        };
        if verify != 0 {
            self.state.faults.pop_front();
            errors |= verify;
        }
        self.finish(errors, ctx);
    }

    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::*;
        vec![
            capability(
                "DMU program, erase and verify commands",
                Modeled,
                "sequences from iLLD, maximum times from the data sheet. The family manual is not \
                 available locally, so the choice between SQER and PROER is partly general knowledge",
            ),
            capability(
                "DMU suspend and resume",
                Partial,
                "erase, burst and verify suspend after the data sheet latency. Only erase resumes",
            ),
            capability(
                "DMU sector protection and passwords",
                Partial,
                "uses values that the device installs. Configuration blocks are not evaluated",
            ),
            capability(
                "DMU configuration blocks, sector replacement and cell counts",
                Unsupported,
                "these commands stop the simulation",
            ),
            capability(
                "DMU wait states, sleep, idle, demand and cranking",
                Partial,
                "stored and reported. They change no access time. Reset values of HF_PWAIT and \
                 HF_DWAIT have no local source",
            ),
            capability(
                "DMU margin reads, ECC encoder control and read disable",
                Unsupported,
                "setting these bits stops the simulation",
            ),
            capability(
                "DMU data flash ECC status",
                Partial,
                "errors come from the device. HF_ECCR stays 0",
            ),
            capability("DMU HSM interface", Unsupported, "no HSM is modeled"),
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
