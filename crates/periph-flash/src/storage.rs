//! Modules that only keep what software writes: FSI, PMU, DOM, DAM, LMU and IOM.
use crate::registers::{Common, Register, RegisterBlock, byte, guard::*, word};
use crate::support::{capability, load, save};
use sim_periph::{
    Capability, CapabilityStatus, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError,
};
use tricore_memory::{BusError, Width};

const NO_MANUAL: &str = "the family manual is not available locally";

const PMU: &[Register] = &[word(0x508, "ID").unsupported(NO_MANUAL)];

const FSI: &[Register] = &[
    byte(0x04, "COMM_1")
        .writable(0, !0)
        .kept_until(ResetKind::System),
    byte(0x05, "COMM_2")
        .writable(0, !0)
        .kept_until(ResetKind::System),
    byte(0x06, "HSMCOMM_1").unsupported("only the HSM reaches this register"),
    byte(0x07, "HSMCOMM_2").unsupported("only the HSM reaches this register"),
];

const DOM: &[Register] = &[
    word(0x000, "PECON")
        .writable(SV | P, 1)
        .unmodeled(4)
        .row(16, 0x20),
    word(0x008, "PRIORITY")
        .writable(SV | P, 0x0007_0FFF)
        .row(16, 0x20),
    word(0x010, "ERRADDR").writable(SV | P, 0).row(16, 0x20),
    word(0x018, "ERR").writable(SV | P, 0).row(16, 0x20),
    word(0x408, "ID").unsupported(NO_MANUAL),
    word(0x410, "PESTAT").writable(SV | P, 0),
    word(0x418, "TIDSTAT").writable(SV | P, 0),
    word(0x420, "TIDEN").writable(SV | P, !0),
    word(0x430, "BRCON")
        .writable(SV | P, 0x000F_E641)
        .reset(0x200),
    word(0x4F0, "ACCEN0").writable(SV | SE, !0).reset(!0),
    word(0x4F8, "ACCEN1").writable(SV | SE, 0),
];

/// DAM and LMU differ in the number of regions and in the read enable offset.
macro_rules! local_memory {
    ($regions:literal, $read:literal, [$($extra:expr),*]) => {
        &[
            word(0x00, "CLC").writable(SV | E | P, 1).supervisor_read(),
            word(0x08, "MODID").unsupported(NO_MANUAL),
            word(0x10, "ACCEN0").writable(SV | SE, !0).reset(!0).supervisor_read(),
            word(0x14, "ACCEN1").writable(SV | SE, !0).supervisor_read(),
            word(0x20, "MEMCON").writable(SV | E | P, 0).unmodeled(0x201).supervisor_read(),
            word(0x50, "RGNLA").writable(SV | SE | P, !0x1F).supervisor_read().row($regions, 16),
            word(0x54, "RGNUA").writable(SV | SE | P, !0x1F).supervisor_read().row($regions, 16),
            word(0x58, "RGNACCENWA").writable(SV | SE | P, !0).supervisor_read().row($regions, 16),
            word(0x5C, "RGNACCENWB").writable(SV | SE | P, !0).supervisor_read().row($regions, 16),
            word($read, "RGNACCENRA").writable(SV | SE | P, !0).supervisor_read().row($regions, 16),
            word($read + 4, "RGNACCENRB").writable(SV | SE | P, !0).supervisor_read().row($regions, 16),
            $($extra),*
        ]
    };
}
const DAM: &[Register] = local_memory!(8, 0xD8, []);
const LMU: &[Register] = local_memory!(16, 0x158, [word(0x24, "SCTRL").unsupported(NO_MANUAL)]);

/// A function register of the IOM: it can only keep its reset value.
const fn monitor(offset: u32, name: &'static str, count: u32) -> Register {
    word(offset, name)
        .writable(P, 0)
        .unmodeled(!0)
        .row(count, 4)
}
const IOM: &[Register] = &[
    word(0x00, "CLC").writable(SV | E | P, 0xFF09).reset(3),
    word(0x08, "ID").unsupported(NO_MANUAL),
    word(0x1C, "KRSTCLR").writable(SV | E | P, 0),
    word(0x20, "KRST1").writable(SV | E | P, 1),
    word(0x24, "KRST0").writable(SV | E | P, 1),
    word(0x28, "ACCEN1").writable(SV | SE, 0),
    word(0x2C, "ACCEN0").writable(SV | SE, !0).reset(!0),
    monitor(0x30, "ECM", 4),
    monitor(0x40, "GTMEXR", 1),
    monitor(0x78, "FPCESR", 1),
    monitor(0x80, "FPCCTR", 16),
    monitor(0xC0, "FPCTIM", 16),
    monitor(0x100, "LAMEWC", 16),
    monitor(0x180, "LAMCFG", 16),
    monitor(0x1C0, "LAMEWS", 16),
];

/// Register storage of one module with the access rules of the manual.
///
/// The device must not expect an effect: the capability note of each module says what is
/// missing.
#[derive(Clone, Debug)]
pub struct Storage {
    regs: RegisterBlock,
    /// Offset of KRSTCLR, which KRST1 and KRST0 follow.
    kernel: Option<u32>,
    feature: &'static str,
    note: &'static str,
}

impl Storage {
    fn new(
        module: &'static str,
        table: &'static [Register],
        common: Common,
        kernel: Option<u32>,
        feature: &'static str,
        note: &'static str,
    ) -> Self {
        Storage {
            regs: RegisterBlock::new(module, table, common),
            kernel,
            feature,
            note,
        }
    }

    pub fn pmu() -> Self {
        let note = "the identification value has no local source";
        Self::new("PMU", PMU, Common::default(), None, "PMU", note)
    }
    /// The flash standard interface. Its registers are bytes.
    pub fn fsi() -> Self {
        let note = "the communication registers keep their value. No flash firmware answers";
        Self::new("FSI", FSI, Common::default(), None, "FSI", note)
    }
    /// The SRI crossbar control.
    pub fn dom() -> Self {
        let common = Common {
            clock: None,
            enable: [Some(0x4F0), None],
        };
        let note = "priorities and error enables are stored. No SRI error is captured, and the \
                    reset values of PRIORITY, PECON and TIDEN have no local source";
        Self::new("DOM", DOM, common, None, "DOM", note)
    }
    pub fn dam() -> Self {
        let note = "clock and access regions are stored and not enforced. Region reset values \
                    have no local source";
        Self::new("DAM", DAM, MEMORY, None, "DAM", note)
    }
    /// An LMU of the TC39x.
    pub fn lmu() -> Self {
        let note = "clock and access regions are stored and not enforced. Access modes are those \
                    of the DAM in the TC37x manual";
        Self::new("LMU", LMU, MEMORY, None, "LMU", note)
    }
    pub fn iom() -> Self {
        let common = Common {
            clock: Some(0),
            enable: [Some(0x2C), None],
        };
        let note = "only the clock, kernel reset and access registers. Configuring a filter or a \
                    monitor stops the simulation";
        Self::new("IOM", IOM, common, Some(0x1C), "IOM", note)
    }
}

const MEMORY: Common = Common {
    clock: Some(0),
    enable: [Some(0x10), Some(0x14)],
};

impl Peripheral for Storage {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, _name: &str) -> Option<IrqLine> {
        None
    }
    fn reset(&mut self, kind: ResetKind, _ctx: &mut Ctx) {
        self.regs.reset(kind);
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
        let w = self.regs.write(offset, width, data, ctx.requester())?;
        let Some(clear) = self.kernel else {
            return Ok(());
        };
        let (krst1, krst0) = (clear + 4, clear + 8);
        if w.offset == clear && w.value & 1 != 0 {
            self.regs.assign(krst0, 2, 0);
        } else if self.regs.get(krst1) & self.regs.get(krst0) & 1 != 0 {
            self.regs.set(krst1, 0);
            self.regs.set(krst0, 2);
        }
        Ok(())
    }
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        self.regs.peek(offset, width)
    }
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }
    fn capabilities(&self) -> Vec<Capability> {
        vec![capability(
            self.feature,
            CapabilityStatus::Partial,
            self.note,
        )]
    }
    fn save(&self) -> Vec<u8> {
        save(&self.regs, &())
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        load(&mut self.regs, state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_kernel::SimTime;
    use sim_periph::Requester;
    use tricore_memory::BusErrorKind;

    fn write(m: &mut Storage, at: u32, v: u32) -> Result<(), BusError> {
        m.write(at, Width::Word, v, &mut Ctx::new(SimTime::ZERO))
    }

    /// IfxIom_enableModule and IfxIom_resetModule.
    #[test]
    fn the_iom_enables_and_resets_but_monitors_nothing() {
        let mut m = Storage::iom();
        write(&mut m, 0, 0x100).unwrap();
        assert_eq!(m.peek(0, Width::Word), Some(0x100));
        write(&mut m, 0x24, 1).unwrap();
        write(&mut m, 0x20, 1).unwrap();
        assert_eq!(m.peek(0x24, Width::Word), Some(2));
        write(&mut m, 0x1C, 1).unwrap();
        assert_eq!(m.peek(0x24, Width::Word), Some(0));
        write(&mut m, 0x180, 0).unwrap();
        let e = write(&mut m, 0x180, 1).unwrap_err();
        assert!(matches!(e.kind, BusErrorKind::Unsupported { .. }));
    }

    #[test]
    fn dam_registers_are_for_the_supervisor() {
        let mut m = Storage::dam();
        write(&mut m, 0x50 + 7 * 16, 0xB040_003F).unwrap();
        assert_eq!(m.peek(0xC0, Width::Word), Some(0xB040_0020));
        let user = Requester {
            supervisor: false,
            ..Requester::OPEN
        };
        let mut ctx = Ctx::with_requester(SimTime::ZERO, user);
        assert_eq!(
            m.read(0xC0, Width::Word, &mut ctx).unwrap_err().kind,
            BusErrorKind::Denied
        );
    }

    /// iLLD IfxDam_reg.h: RGNACCEN0_RB and RGNACCEN7_RB. IfxLmu_reg.h: RGNACCEN15_RA.
    #[test]
    fn the_read_enables_are_pairs_every_16_bytes() {
        for (mut m, at, gap) in [
            (Storage::dam(), 0xDC, 0xE0),
            (Storage::dam(), 0x14C, 0x110),
            (Storage::lmu(), 0x248, 0x160),
        ] {
            write(&mut m, at, 0x1234_5678).unwrap();
            assert_eq!(m.peek(at, Width::Word), Some(0x1234_5678));
            assert_eq!(m.peek(gap, Width::Word), None);
        }
    }

    /// The printed reset value of DOM0_BRCON, and the byte registers of the FSI.
    #[test]
    fn resets_and_widths() {
        assert_eq!(Storage::dom().peek(0x430, Width::Word), Some(0x200));
        let mut f = Storage::fsi();
        let mut ctx = Ctx::new(SimTime::ZERO);
        f.write(5, Width::Byte, 0xA5, &mut ctx).unwrap();
        f.reset(ResetKind::Application, &mut ctx);
        assert_eq!(f.read(5, Width::Byte, &mut ctx), Ok(0xA5));
        assert!(f.read(4, Width::Word, &mut ctx).is_err());
    }
}
