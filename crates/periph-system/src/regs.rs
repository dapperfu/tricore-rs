//! Register files described by tables: decoding, byte lanes, write masks, protection and the
//! reset that restores each register. Behavior stays in the models.
use serde::Serialize;
use serde::de::DeserializeOwned;
use sim_periph::{Capability, CapabilityStatus, Requester, ResetKind, StateError};
use tricore_memory::{Access, BusError, BusErrorKind, Width};

/// Which writes a register accepts. The letters are those of the access columns of the manual.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Guard {
    /// U, SV
    Any,
    /// SV
    Supervisor,
    /// SV, E
    Endinit,
    /// SV, SE
    Safety,
    /// SV, and SE or the ENDINIT of one CPU
    SafetyOrCpu(u8),
    /// SV, CEn
    CpuEndinit(u8),
    /// U, SV, CPUn: only this CPU
    Master(u8),
    /// BE, and ST, because the start-up software has finished when a program runs.
    Never,
}

/// The mildest reset that restores a register.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Class {
    PowerOn,
    System,
    Application,
}

impl Class {
    fn restored_by(self, kind: ResetKind) -> bool {
        match kind {
            ResetKind::PowerOn => true,
            ResetKind::System => self >= Class::System,
            ResetKind::Application => self >= Class::Application,
            ResetKind::Module => false,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Reg {
    pub name: &'static str,
    pub off: u32,
    pub reset: u32,
    /// Bits that a write stores.
    pub w: u32,
    /// Bits that select behavior without a model. Writing a one to them is refused.
    pub trap: u32,
    pub guard: Guard,
    pub class: Class,
    /// Only 32-bit writes.
    pub word: bool,
    /// The register exists on hardware and has no model.
    pub absent: bool,
}

impl Reg {
    pub const fn new(
        name: &'static str,
        off: u32,
        reset: u32,
        w: u32,
        guard: Guard,
        class: Class,
    ) -> Self {
        Reg {
            name,
            off,
            reset,
            w,
            trap: 0,
            guard,
            class,
            word: false,
            absent: false,
        }
    }
    pub const fn ro(name: &'static str, off: u32, reset: u32, class: Class) -> Self {
        Self::new(name, off, reset, 0, Guard::Never, class)
    }
    pub const fn absent(name: &'static str, off: u32) -> Self {
        let mut r = Self::new(name, off, 0, 0, Guard::Any, Class::Application);
        r.absent = true;
        r
    }
    pub const fn traps(mut self, bits: u32) -> Self {
        self.trap = bits;
        self
    }
    pub const fn word(mut self) -> Self {
        self.word = true;
        self
    }
}

/// A checked register write: the new register content and which bits the access carried.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Write {
    pub reg: Reg,
    /// Write data in register position. Bits outside the accessed bytes are zero.
    pub data: u32,
    /// The old content with the writable bits replaced.
    pub merged: u32,
}

/// The register content of a model, kept apart from its state so that a snapshot holds values only.
#[derive(Clone, Debug)]
pub(crate) struct File {
    module: &'static str,
    regs: Vec<Reg>,
    vals: Vec<u32>,
}

impl File {
    pub fn new(module: &'static str, mut regs: Vec<Reg>) -> Self {
        regs.sort_by_key(|r| r.off);
        let vals = regs.iter().map(|r| r.reset).collect();
        File { module, regs, vals }
    }
    fn index(&self, off: u32) -> Option<usize> {
        self.regs.binary_search_by_key(&off, |r| r.off).ok()
    }
    /// Content of the register at a word offset. Zero when this device has no such register.
    pub fn get(&self, off: u32) -> u32 {
        let value = self.index(off).and_then(|i| self.vals.get(i));
        value.copied().unwrap_or(0)
    }
    pub fn put(&mut self, off: u32, value: u32) {
        if let Some(v) = self.index(off).and_then(|i| self.vals.get_mut(i)) {
            *v = value;
        }
    }
    pub fn set_bits(&mut self, off: u32, mask: u32, value: u32) {
        self.put(off, (self.get(off) & !mask) | (value & mask));
    }
    pub fn reset(&mut self, kind: ResetKind) {
        for (r, v) in self.regs.iter().zip(&mut self.vals) {
            if r.class.restored_by(kind) {
                *v = r.reset;
            }
        }
    }
    pub fn values(&self) -> &[u32] {
        &self.vals
    }
    /// Restores saved values. The length differs when they come from another device.
    pub fn restore(&mut self, values: Vec<u32>) -> Result<(), StateError> {
        if values.len() != self.vals.len() {
            let what = format!("{} has other registers here", self.module);
            return Err(StateError(what));
        }
        self.vals = values;
        Ok(())
    }

    pub fn unsupported(&self, off: u32, width: Width, access: Access, what: &str) -> BusError {
        let what = format!("{}: {what}", self.module);
        error(off, width, access, BusErrorKind::Unsupported { what })
    }

    /// Finds the register of an access and the position of the access in it.
    pub fn locate(&self, off: u32, width: Width, access: Access) -> Result<(Reg, u32), BusError> {
        let size = width.bytes();
        let found = self
            .index(off & !3)
            .and_then(|i| self.regs.get(i))
            .filter(|_| size <= 4 && off.is_multiple_of(size));
        let reg = found.ok_or_else(|| error(off, width, access, BusErrorKind::Denied))?;
        if reg.absent {
            let what = format!("{} has no model", reg.name);
            return Err(self.unsupported(off, width, access, &what));
        }
        Ok((*reg, 8 * (off & 3)))
    }

    /// Checks protection and applies the write mask. `cpu_open` tells whether the ENDINIT of a
    /// given CPU is clear, which the requester does not carry for other CPUs.
    pub fn check_write(
        &self,
        off: u32,
        width: Width,
        data: u32,
        who: Requester,
        cpu_open: impl Fn(u8) -> bool,
    ) -> Result<Write, BusError> {
        let (reg, shift) = self.locate(off, width, Access::Write)?;
        let sv = who.supervisor;
        let allowed = match reg.guard {
            Guard::Any => true,
            Guard::Supervisor => sv,
            Guard::Endinit => sv && who.endinit_open,
            Guard::Safety => sv && who.safety_open,
            Guard::SafetyOrCpu(n) => sv && (who.safety_open || cpu_open(n)),
            Guard::CpuEndinit(n) => sv && cpu_open(n),
            Guard::Master(n) => who.master.0 == n,
            Guard::Never => false,
        };
        if !allowed || (reg.word && width != Width::Word) {
            return Err(error(off, width, Access::Write, BusErrorKind::Denied));
        }
        let data = (data & mask(width)) << shift;
        let trapped = data & reg.trap;
        if trapped != 0 {
            let what = format!("{} bits 0x{trapped:08X} have no model", reg.name);
            return Err(self.unsupported(off, width, Access::Write, &what));
        }
        let w = reg.w & (mask(width) << shift);
        Ok(Write {
            reg,
            data,
            merged: (self.get(reg.off) & !w) | (data & w),
        })
    }
}

fn error(addr: u32, width: Width, access: Access, kind: BusErrorKind) -> BusError {
    BusError {
        addr,
        access,
        width,
        kind,
    }
}

/// The accessed part of a register value, right-aligned.
pub(crate) fn part(value: u32, shift: u32, width: Width) -> u32 {
    (value >> shift) & mask(width)
}

fn mask(width: Width) -> u32 {
    match width {
        Width::Byte => 0xFF,
        Width::Half => 0xFFFF,
        Width::Word | Width::Double => u32::MAX,
    }
}

/// The field of `len` bits at `lo`.
pub(crate) const fn field(value: u32, lo: u32, len: u32) -> u32 {
    (value >> lo) & ((1 << len) - 1)
}

pub(crate) fn save<S: Serialize>(state: &S) -> Vec<u8> {
    // Plain data into a growable buffer has no failure path in postcard.
    postcard::to_stdvec(state).expect("in-memory encoding")
}

pub(crate) fn load<S: DeserializeOwned>(bytes: &[u8]) -> Result<S, StateError> {
    match postcard::take_from_bytes::<S>(bytes) {
        Ok((state, [])) => Ok(state),
        Ok(_) => Err(StateError("bytes after the end".into())),
        Err(e) => Err(StateError(e.to_string())),
    }
}

pub(crate) fn cap(feature: &str, status: CapabilityStatus, note: &str) -> Capability {
    Capability {
        feature: feature.into(),
        status,
        note: note.into(),
    }
}
