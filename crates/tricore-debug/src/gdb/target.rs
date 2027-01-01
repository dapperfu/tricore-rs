use std::fmt;
use tricore_memory::BusError;

/// A register as the debugger names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Register {
    D(u8),
    A(u8),
    /// A core special function register, by its CSFR offset. This includes PC (0xFE08), PSW,
    /// PCXI and the other registers that instructions use directly.
    Csfr(u16),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BreakKind {
    Execute,
    Write,
    Read,
    /// Read or write.
    Access,
}

/// How the cores go on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Resume {
    Continue,
    /// One instruction of this core. The others run on meanwhile.
    Step(usize),
}

/// Why the cores stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    /// At a breakpoint, before its instruction, or at a DEBUG instruction.
    Breakpoint { core: usize },
    /// `kind` is the kind of the watchpoint that was hit.
    Watchpoint {
        core: usize,
        address: u32,
        kind: BreakKind,
    },
    /// The step is done.
    Stepped { core: usize },
    /// The simulation cannot go on, for example at something that is not modeled.
    Fault { core: usize, message: String },
    /// A limit of time or instructions is reached. The program may be continued.
    Limit { message: String },
}

/// Why a request of the debugger failed. The code is a Linux error number, as gdbserver uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TargetError {
    pub code: u8,
    pub message: String,
}

impl TargetError {
    pub fn new(code: u8, message: impl Into<String>) -> Self {
        TargetError {
            code,
            message: message.into(),
        }
    }
    /// EINVAL.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(22, message)
    }
    /// EOPNOTSUPP.
    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(95, message)
    }
}

impl fmt::Display for TargetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for TargetError {}

impl From<BusError> for TargetError {
    /// EFAULT.
    fn from(e: BusError) -> Self {
        Self::new(14, e.to_string())
    }
}

/// A device under the debugger's control. Cores are numbered from 0.
pub trait Target {
    /// At least 1, and constant.
    fn cores(&self) -> usize;
    /// A short name, such as `CPU0`.
    fn core_name(&self, core: usize) -> String;

    /// `None` when the device has no such register or its value is not modeled.
    fn read_register(&self, core: usize, register: Register) -> Option<u32>;
    fn write_register(
        &mut self,
        core: usize,
        register: Register,
        value: u32,
    ) -> Result<(), TargetError>;

    /// Reads without side effects, as the core sees memory. Returns how many bytes from the
    /// start of `out` could be read.
    fn read_memory(&self, core: usize, address: u32, out: &mut [u8]) -> usize;
    /// Writes with the rights of a debugger, so flash and protected memory can be changed.
    fn write_memory(&mut self, core: usize, address: u32, data: &[u8]) -> Result<(), TargetError>;

    /// Applies to all cores. A breakpoint survives a reset. `len` is the instruction size for
    /// [`BreakKind::Execute`] and the watched size otherwise.
    fn set_breakpoint(
        &mut self,
        kind: BreakKind,
        address: u32,
        len: u32,
    ) -> Result<(), TargetError>;
    /// A breakpoint that does not exist is no error.
    fn clear_breakpoint(
        &mut self,
        kind: BreakKind,
        address: u32,
        len: u32,
    ) -> Result<(), TargetError>;

    /// Runs for a short, bounded time and returns `None` when nothing stopped the cores.
    /// The caller then calls again with the same argument, unless the debugger interrupts.
    ///
    /// A breakpoint at the present PC must not stop a core again when `first` is set, because
    /// the debugger continues from there.
    fn run(&mut self, resume: Resume, first: bool) -> Result<Option<Stop>, TargetError>;

    fn reset(&mut self) -> Result<(), TargetError>;

    /// A command of `monitor`, other than `reset`. Returns the text to print.
    fn monitor(&mut self, core: usize, command: &str) -> Result<String, TargetError>;
}
