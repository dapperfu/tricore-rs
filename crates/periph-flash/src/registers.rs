//! A table-driven register file: offsets, reset values, write masks and write protection are
//! data, and only registers with side effects need code in their model.
use crate::support::{denied, unsupported};
use sim_periph::{Requester, ResetKind, StateError};
use tricore_memory::{Access, BusError, Width};

/// Write protection of a register, in the abbreviations of the register overview tables.
pub mod guard {
    /// Supervisor mode only.
    pub const SV: u8 = 1;
    /// ENDINIT of the accessing CPU is open.
    pub const E: u8 = 1 << 1;
    /// Safety ENDINIT is open.
    pub const SE: u8 = 1 << 2;
    /// The master is enabled in ACCEN0 or ACCEN1.
    pub const P: u8 = 1 << 3;
    /// A write is a bus error.
    pub const BE: u8 = 1 << 4;
    /// Accesses use the whole register, and narrower ones are refused.
    pub const WHOLE: u8 = 1 << 5;
    /// Reads also need supervisor mode.
    pub const READ_SV: u8 = 1 << 6;
}

/// One register, or a row of equal registers.
#[derive(Clone, Copy, Debug)]
pub struct Register {
    offset: u32,
    bytes: u32,
    count: u32,
    stride: u32,
    pub name: &'static str,
    reset: u32,
    resets: u8,
    write: u32,
    unmodeled: u32,
    guard: u8,
    unsupported: Option<&'static str>,
}

const fn register(offset: u32, bytes: u32, name: &'static str) -> Register {
    Register {
        offset,
        bytes,
        count: 1,
        stride: bytes,
        name,
        reset: 0,
        resets: rank(ResetKind::Application),
        write: 0,
        unmodeled: 0,
        guard: guard::BE,
        unsupported: None,
    }
}

/// A 32-bit register. Without further calls it reads 0 and refuses writes.
pub const fn word(offset: u32, name: &'static str) -> Register {
    register(offset, 4, name)
}
pub const fn half(offset: u32, name: &'static str) -> Register {
    register(offset, 2, name)
}
pub const fn byte(offset: u32, name: &'static str) -> Register {
    register(offset, 1, name)
}

const fn rank(kind: ResetKind) -> u8 {
    match kind {
        ResetKind::Module => 0,
        ResetKind::Application => 1,
        ResetKind::System => 2,
        ResetKind::PowerOn => 3,
    }
}

impl Register {
    /// Who may write, and the bits that keep the written value.
    pub const fn writable(mut self, guard: u8, mask: u32) -> Self {
        self.guard = guard;
        self.write = mask;
        self
    }
    /// The reset value. The register takes it on an application reset and stronger ones, unless
    /// `kept_until` says otherwise.
    pub const fn reset(mut self, value: u32) -> Self {
        self.reset = value;
        self
    }
    /// The weakest reset that affects the register.
    pub const fn kept_until(mut self, kind: ResetKind) -> Self {
        self.resets = rank(kind);
        self
    }
    pub const fn row(mut self, count: u32, stride: u32) -> Self {
        self.count = count;
        self.stride = stride;
        self
    }
    /// Bits whose function is not modeled. A write that changes one is unsupported.
    pub const fn unmodeled(mut self, mask: u32) -> Self {
        self.unmodeled = mask;
        self
    }
    /// Every access is unsupported, for this reason.
    pub const fn unsupported(mut self, why: &'static str) -> Self {
        self.unsupported = Some(why);
        self
    }
    pub const fn supervisor_read(mut self) -> Self {
        self.guard |= guard::READ_SV;
        self
    }
}

/// Offsets of the registers with a meaning common to all modules.
#[derive(Clone, Copy, Debug, Default)]
pub struct Common {
    /// CLC. While its DISS bit is set, all other registers refuse accesses.
    pub clock: Option<u32>,
    pub enable: [Option<u32>; 2],
}

/// An accepted write, positioned in the register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Write {
    /// Offset of the register, also for a narrow access inside it.
    pub offset: u32,
    /// Element number in a row.
    pub index: u32,
    /// Bits that the access covers.
    pub mask: u32,
    pub value: u32,
}

#[derive(Clone, Copy)]
struct Slot {
    register: &'static Register,
    index: u32,
    /// Position in the value array.
    at: usize,
    shift: u32,
}

/// The registers of one module instance.
#[derive(Clone, Debug)]
pub struct RegisterBlock {
    module: &'static str,
    table: &'static [Register],
    common: Common,
    values: Vec<u32>,
}

const DISR: u32 = 1;
const DISS: u32 = 1 << 1;

impl RegisterBlock {
    pub fn new(module: &'static str, table: &'static [Register], common: Common) -> Self {
        let values = table
            .iter()
            .flat_map(|r| std::iter::repeat_n(r.reset, r.count as usize))
            .collect();
        RegisterBlock {
            module,
            table,
            common,
            values,
        }
    }

    fn find(&self, offset: u32) -> Option<Slot> {
        let mut first = 0;
        for register in self.table {
            if let Some(inner) = offset.checked_sub(register.offset) {
                let (index, byte) = (inner / register.stride, inner % register.stride);
                if index < register.count && byte < register.bytes {
                    return Some(Slot {
                        register,
                        index,
                        at: first + index as usize,
                        shift: byte * 8,
                    });
                }
            }
            first += register.count as usize;
        }
        None
    }

    /// The register at this offset, when the access may reach it at all.
    fn slot(
        &self,
        offset: u32,
        width: Width,
        access: Access,
        by: Requester,
    ) -> Result<Slot, BusError> {
        let refuse = || denied(offset, access, width);
        let slot = self.find(offset).ok_or_else(refuse)?;
        let r = slot.register;
        if let Some(why) = r.unsupported {
            let what = format!("{}_{}: {why}", self.module, r.name);
            return Err(unsupported(offset, access, width, what));
        }
        let bytes = width.bytes();
        let whole = r.guard & guard::WHOLE != 0;
        let fits = if whole {
            bytes == r.bytes && slot.shift == 0
        } else {
            offset.is_multiple_of(bytes) && slot.shift / 8 + bytes <= r.bytes
        };
        if !fits || self.stopped() && self.common.clock != Some(r.offset) {
            return Err(refuse());
        }
        if access == Access::Read && r.guard & guard::READ_SV != 0 && !by.supervisor {
            return Err(refuse());
        }
        Ok(slot)
    }

    /// The module clock is disabled.
    pub fn stopped(&self) -> bool {
        self.common.clock.is_some_and(|c| self.get(c) & DISS != 0)
    }

    fn enabled(&self, by: Requester) -> bool {
        let tag = u32::from(by.master.0);
        self.common
            .enable
            .get((tag / 32) as usize)
            .copied()
            .flatten()
            .is_some_and(|r| self.get(r) >> (tag % 32) & 1 != 0)
    }

    pub fn read(&self, offset: u32, width: Width, by: Requester) -> Result<u32, BusError> {
        let slot = self.slot(offset, width, Access::Read, by)?;
        let value = self.values.get(slot.at).copied().unwrap_or(0);
        Ok((value >> slot.shift) & width.mask() as u32)
    }

    pub fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        let slot = self.find(offset)?;
        let end = slot.shift / 8 + width.bytes();
        if slot.register.unsupported.is_some() || end > slot.register.bytes {
            return None;
        }
        Some((self.values.get(slot.at)? >> slot.shift) & width.mask() as u32)
    }

    /// Checks a write without storing it, for a model that decides about it first.
    pub fn check(
        &self,
        offset: u32,
        width: Width,
        data: u32,
        by: Requester,
    ) -> Result<Write, BusError> {
        let slot = self.slot(offset, width, Access::Write, by)?;
        let r = slot.register;
        let needs = |bit| r.guard & bit != 0;
        if needs(guard::BE)
            || needs(guard::SV) && !by.supervisor
            || needs(guard::E) && !by.endinit_open
            || needs(guard::SE) && !by.safety_open
            || needs(guard::P) && !self.enabled(by)
        {
            return Err(denied(offset, Access::Write, width));
        }
        let mask = (width.mask() as u32) << slot.shift;
        let value = (data << slot.shift) & mask;
        let old = self.values.get(slot.at).copied().unwrap_or(0);
        let changed = (value ^ old) & mask & r.unmodeled;
        if changed != 0 {
            let what = format!(
                "{}_{}: the function of bits 0x{changed:08X} is not modeled",
                self.module, r.name
            );
            return Err(unsupported(offset, Access::Write, width, what));
        }
        Ok(Write {
            offset: r.offset + slot.index * r.stride,
            index: slot.index,
            mask,
            value,
        })
    }

    /// Stores the plain read-write bits of a checked write.
    pub fn store(&mut self, write: Write) {
        let Some(slot) = self.find(write.offset) else {
            return;
        };
        let mask = write.mask & slot.register.write;
        if let Some(value) = self.values.get_mut(slot.at) {
            *value = *value & !mask | write.value & mask;
            if self.common.clock == Some(slot.register.offset) {
                *value = *value & !DISS | (*value & DISR) << 1;
            }
        }
    }

    pub fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        by: Requester,
    ) -> Result<Write, BusError> {
        let write = self.check(offset, width, data, by)?;
        self.store(write);
        Ok(write)
    }

    /// The value as hardware sees it. Zero for an offset without a register.
    pub fn get(&self, offset: u32) -> u32 {
        self.find(offset)
            .and_then(|s| self.values.get(s.at).copied())
            .unwrap_or(0)
    }
    pub fn set(&mut self, offset: u32, value: u32) {
        if let Some(slot) = self.find(offset)
            && let Some(v) = self.values.get_mut(slot.at)
        {
            *v = value;
        }
    }
    /// Changes the bits of `mask` only.
    pub fn assign(&mut self, offset: u32, mask: u32, value: u32) {
        self.set(offset, self.get(offset) & !mask | value & mask);
    }

    fn reset_where(&mut self, affected: impl Fn(&Register) -> bool) {
        let mut values = self.values.iter_mut();
        for r in self.table {
            for value in values.by_ref().take(r.count as usize) {
                if affected(r) {
                    *value = r.reset;
                }
            }
        }
    }
    /// A chip reset. It leaves registers of a stronger class alone.
    pub fn reset(&mut self, kind: ResetKind) {
        self.reset_where(|r| rank(kind) >= r.resets);
    }
    /// A kernel reset, which affects the registers from `first` to the end of the module.
    pub fn reset_from(&mut self, first: u32) {
        self.reset_where(|r| r.offset >= first);
    }

    pub fn values(&self) -> &[u32] {
        &self.values
    }
    pub fn restore(&mut self, values: Vec<u32>) -> Result<(), StateError> {
        if values.len() != self.values.len() {
            return Err(StateError(format!("{} has other registers", self.module)));
        }
        self.values = values;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tricore_memory::BusErrorKind;

    const TABLE: &[Register] = &[
        word(0x00, "CLC").writable(guard::SV | guard::E, 1).reset(3),
        word(0x04, "CFG")
            .writable(guard::SV | guard::SE | guard::P, 0x00FF_00FF)
            .unmodeled(0x0001_0000)
            .reset(0x1100),
        word(0x10, "ROW").writable(guard::WHOLE, !0).row(3, 8),
        half(0x30, "HALF")
            .writable(0, !0)
            .kept_until(ResetKind::PowerOn),
        word(0x40, "ACCEN0").writable(guard::SV, !0).reset(!0),
        word(0x50, "GONE").unsupported("no source"),
    ];
    const OPEN: Requester = Requester::OPEN;

    fn block() -> RegisterBlock {
        let common = Common {
            clock: Some(0),
            enable: [Some(0x40), None],
        };
        let mut b = RegisterBlock::new("M", TABLE, common);
        b.write(0, Width::Word, 0, OPEN).unwrap();
        b
    }
    fn kind<T: std::fmt::Debug>(r: Result<T, BusError>) -> BusErrorKind {
        r.unwrap_err().kind
    }

    #[test]
    fn narrow_writes_touch_their_bytes_and_the_mask_applies() {
        let mut b = block();
        b.write(4, Width::Byte, 0xAB, OPEN).unwrap();
        assert_eq!(b.read(4, Width::Word, OPEN), Ok(0x11AB));
        b.write(4, Width::Word, 0xFFFE_FFFF, OPEN).unwrap();
        assert_eq!(b.get(4), 0x00FE_11FF);
        assert_eq!(b.read(6, Width::Half, OPEN), Ok(0x00FE));
    }

    #[test]
    fn each_protection_refuses_alone() {
        let mut b = block();
        for by in [
            Requester {
                supervisor: false,
                ..OPEN
            },
            Requester {
                safety_open: false,
                ..OPEN
            },
        ] {
            assert_eq!(kind(b.write(4, Width::Word, 0, by)), BusErrorKind::Denied);
        }
        b.write(0x40, Width::Word, !(1 << OPEN.master.0), OPEN)
            .unwrap();
        assert_eq!(kind(b.write(4, Width::Word, 0, OPEN)), BusErrorKind::Denied);
        assert_eq!(b.get(4), 0x1100);
    }

    #[test]
    fn a_stopped_module_answers_at_its_clock_register_only() {
        let mut b = block();
        b.write(0, Width::Word, 1, OPEN).unwrap();
        assert_eq!(b.read(0, Width::Word, OPEN), Ok(3));
        assert_eq!(kind(b.read(4, Width::Word, OPEN)), BusErrorKind::Denied);
    }

    #[test]
    fn rows_gaps_and_whole_accesses() {
        let mut b = block();
        let w = b.write(0x18, Width::Word, 7, OPEN).unwrap();
        assert_eq!((w.index, b.get(0x18), b.get(0x10)), (1, 7, 0));
        for (offset, width) in [
            (0x14, Width::Word),
            (0x28, Width::Word),
            (0x18, Width::Byte),
        ] {
            assert_eq!(kind(b.read(offset, width, OPEN)), BusErrorKind::Denied);
        }
    }

    #[test]
    fn unmodeled_bits_may_be_written_back_but_not_changed() {
        let mut b = block();
        b.write(4, Width::Word, 0, OPEN).unwrap();
        for r in [
            b.write(4, Width::Word, 0x0001_0000, OPEN).map(|_| ()),
            b.read(0x50, Width::Word, OPEN).map(|_| ()),
        ] {
            assert!(matches!(kind(r), BusErrorKind::Unsupported { .. }));
        }
    }

    #[test]
    fn resets_respect_the_class_of_a_register() {
        let mut b = block();
        b.write(0x30, Width::Half, 5, OPEN).unwrap();
        b.write(4, Width::Word, 0, OPEN).unwrap();
        b.reset(ResetKind::System);
        assert_eq!((b.get(0x30), b.get(4)), (5, 0x1100));
        b.reset(ResetKind::PowerOn);
        assert_eq!(b.get(0x30), 0);
    }
}
