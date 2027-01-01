//! Control unit of the system peripheral bus, with its error capture.
use crate::registers::{Common, Register, RegisterBlock, guard::*, word};
use crate::support::{capability, load, save};
use sim_periph::{
    Capability, CapabilityStatus, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind, StateError,
};
use tricore_memory::{BusError, Width};

const ECON: u32 = 0x20;
const EADD: u32 = 0x24;
const EDAT: u32 = 0x28;
const ALSTAT: u32 = 0x60;
const ALCLR: u32 = 0x70;
const COUNT: u32 = 0x3FFF;

/// A register of the debug part. Hardware breakpoints on the bus are not modeled.
const fn debug(offset: u32, name: &'static str) -> Register {
    word(offset, name)
        .writable(SV | P, 0)
        .unmodeled(!0)
        .kept_until(ResetKind::PowerOn)
}

const TABLE: &[Register] = &[
    word(0x08, "ID").unsupported("the family manual is not available locally"),
    word(0x10, "CON").writable(SV | P, 0xFF01_FFFF),
    word(0x14, "PRIOH")
        .writable(SV | E | P, !0)
        .reset(0xFEDC_8888),
    word(0x18, "PRIOL")
        .writable(SV | E | P, !0)
        .reset(0x8854_3210),
    word(ECON, "ECON").writable(SV | P, !0),
    word(EADD, "EADD").writable(SV | P, !0),
    word(EDAT, "EDAT").writable(SV | P, !0),
    debug(0x30, "DBCNTL"),
    debug(0x34, "DBGRNT").reset(0xFFFF),
    debug(0x38, "DBADR1"),
    debug(0x3C, "DBADR2"),
    debug(0x40, "DBBOS"),
    word(0x44, "DBGNTT")
        .reset(0xFFFF)
        .kept_until(ResetKind::PowerOn),
    word(0x48, "DBADRT"),
    word(0x4C, "DBBOST"),
    word(0x50, "DBDAT"),
    word(ALSTAT, "ALSTAT").writable(SV | P, 0).row(4, 4),
    word(ALCLR, "ALCLR").writable(SV | P, 0).row(4, 4),
    word(0x80, "ALCTRL").writable(SV | P, 0),
    word(0x84, "FEGEN").writable(SV | SE, 0).unmodeled(!0),
    word(0xF8, "ACCEN1").writable(SV | SE, 0),
    word(0xFC, "ACCEN0").writable(SV | SE, !0).reset(!0),
];

/// A failed transfer on the peripheral bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BusFault {
    pub addr: u32,
    pub data: u32,
    pub write: bool,
    pub supervisor: bool,
    /// Master tag and operation code as on the bus.
    pub tag: u8,
    pub opcode: u8,
    /// No slave answered. Otherwise a slave answered with an error.
    pub timeout: bool,
}

#[derive(Clone, Debug)]
pub struct Sbcu(RegisterBlock);

impl Default for Sbcu {
    fn default() -> Self {
        Self::new()
    }
}

/// Source of `Effect::Trigger`, a pulse for each fault: ALM7[20].
pub const SBCU_ERROR: u16 = 0;

impl Sbcu {
    pub fn new() -> Self {
        let common = Common {
            clock: None,
            enable: [Some(0xFC), None],
        };
        Sbcu(RegisterBlock::new("SBCU", TABLE, common))
    }

    /// Captures the first fault and counts all. Software starts a new capture by clearing the
    /// count in ECON.
    pub fn capture(&mut self, fault: BusFault, ctx: &mut Ctx) {
        let old = self.0.get(ECON);
        if old & COUNT != 0 {
            let count = (old & COUNT).saturating_add(1).min(COUNT);
            self.0.assign(ECON, COUNT, count);
        } else {
            // ACK is 2 for an error acknowledge. WRN and RDN are active low.
            let answer = if fault.timeout { 1 << 14 } else { 2 << 17 };
            let direction = if fault.write { 1 << 21 } else { 1 << 20 };
            let econ = 1
                | answer
                | u32::from(fault.supervisor) << 19
                | direction
                | u32::from(fault.tag & 0x3F) << 22
                | u32::from(fault.opcode & 0xF) << 28;
            self.0.set(ECON, econ);
            self.0.set(EADD, fault.addr);
            self.0.set(EDAT, fault.data);
        }
        ctx.service(IrqLine(0));
        for level in [true, false] {
            ctx.push(Effect::Trigger {
                source: SBCU_ERROR,
                level,
            });
        }
    }
}

impl Peripheral for Sbcu {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        (name == "SR").then_some(IrqLine(0))
    }
    fn reset(&mut self, kind: ResetKind, _ctx: &mut Ctx) {
        self.0.reset(kind);
    }
    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        self.0.read(offset, width, ctx.requester())
    }
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        let w = self.0.write(offset, width, data, ctx.requester())?;
        if w.offset.wrapping_sub(ALCLR) < 16 {
            self.0.assign(ALSTAT + w.index * 4, w.value, 0);
        }
        Ok(())
    }
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        self.0.peek(offset, width)
    }
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }
    fn capabilities(&self) -> Vec<Capability> {
        vec![
            capability(
                "SBCU error capture",
                CapabilityStatus::Partial,
                "the device reports faults. Locking after the first fault and the ACK code are \
                 general knowledge, and the reset value of CON has no local source: the family \
                 manual is not available locally",
            ),
            capability(
                "SBCU debug triggers and error generation",
                CapabilityStatus::Unsupported,
                "changing these registers stops the simulation",
            ),
        ]
    }
    fn save(&self) -> Vec<u8> {
        save(&self.0, &())
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        load(&mut self.0, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_kernel::SimTime;

    #[test]
    fn the_first_fault_stays_until_the_count_is_cleared() {
        let mut b = Sbcu::new();
        let mut ctx = Ctx::new(SimTime::ZERO);
        let fault = BusFault {
            addr: 0xF000_0104,
            data: 5,
            write: true,
            supervisor: true,
            tag: 3,
            opcode: 2,
            timeout: false,
        };
        b.capture(fault, &mut ctx);
        b.capture(BusFault { addr: 1, ..fault }, &mut ctx);
        // OPC 2, TAG 3, RDN, SVM, ACK 2, count 2.
        assert_eq!(b.0.get(ECON), 0x20EC_0002);
        assert_eq!((b.0.get(EADD), b.0.get(EDAT)), (0xF000_0104, 5));
        b.write(ECON, Width::Word, 0, &mut ctx).unwrap();
        b.capture(BusFault { addr: 1, ..fault }, &mut ctx);
        assert_eq!(b.0.get(EADD), 1);
        let service = Effect::Service { line: IrqLine(0) };
        let alarm = |level| Effect::Trigger {
            source: SBCU_ERROR,
            level,
        };
        let one = [service, alarm(true), alarm(false)];
        assert_eq!(ctx.effects(), [one.clone(), one.clone(), one].concat());
    }

    #[test]
    fn priorities_have_the_printed_reset_values() {
        let mut b = Sbcu::new();
        let mut ctx = Ctx::new(SimTime::ZERO);
        b.write(0x18, Width::Word, 0, &mut ctx).unwrap();
        b.reset(ResetKind::Application, &mut ctx);
        assert_eq!(b.peek(0x14, Width::Word), Some(0xFEDC_8888));
        assert_eq!(b.peek(0x18, Width::Word), Some(0x8854_3210));
        assert!(b.write(0x30, Width::Word, 1 << 12, &mut ctx).is_err());
    }
}
