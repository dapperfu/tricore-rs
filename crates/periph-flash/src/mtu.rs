//! Memory test unit: memory clearing through the test controllers, and their error flags.
use crate::registers::{Common, Register, RegisterBlock, guard::*, half, word};
use crate::support::{capability, denied, load, save, unsupported};
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, Effect, IrqLine, Peripheral, Port, ResetKind,
    StateError,
};
use tricore_memory::{Access, BusError, Width};

const MEMTEST: u32 = 0x10;
const CONTROLLERS: u32 = 0x1000;
const STRIDE: u32 = 0x100;
const COUNT: u32 = 96;
const CONFIG0: u32 = CONTROLLERS;
const CONFIG1: u32 = CONTROLLERS + 2;
const MCONTROL: u32 = CONTROLLERS + 4;
const RANGE: u32 = CONTROLLERS + 8;
const ECCD: u32 = CONTROLLERS + 0x10;
const ETRR: u32 = CONTROLLERS + 0x12;
const FAULTSTS: u32 = CONTROLLERS + 0xF0;

/// A 16-bit register of the test controllers.
const fn mc(offset: u32, name: &'static str) -> Register {
    half(CONTROLLERS + offset, name).row(COUNT, STRIDE)
}

const TABLE: &[Register] = &[
    word(0x00, "CLC").writable(SV | E | P, 9).reset(3),
    word(0x08, "ID").unsupported("the family manual is not available locally"),
    word(MEMTEST, "MEMTEST").writable(SV | SE | P, !0).row(3, 4),
    word(0x1C, "MEMMAP")
        .writable(SV | SE | P, 0)
        .unmodeled(0x14A5),
    word(0x38, "MEMSTAT").row(3, 4),
    word(0x50, "MEMDONE").reset(!0).row(3, 4),
    word(0x60, "MEMFDA").row(3, 4),
    word(0xF8, "ACCEN1"),
    word(0xFC, "ACCEN0").writable(SV | SE, !0).reset(!0),
    mc(0x00, "MC_CONFIG0").writable(P | WHOLE, 0xF0FF),
    mc(0x02, "MC_CONFIG1").writable(P | WHOLE, 0xFFFF),
    mc(0x04, "MC_MCONTROL").writable(SV | SE | P | WHOLE, 0xC6FF),
    mc(0x06, "MC_MSTATUS").reset(1),
    mc(0x08, "MC_RANGE").writable(P | WHOLE, 0xFFFF),
    mc(0x0C, "MC_REVID").unsupported("the family manual is not available locally"),
    mc(0x0E, "MC_ECCS").writable(SV | SE | P | WHOLE, 0x077F),
    // SERR, UCERR and FAULTSTS.OPERR[0] are set for every memory after a system reset.
    mc(0x10, "MC_ECCD")
        .writable(SV | P | WHOLE, 0)
        .reset(5)
        .kept_until(ResetKind::System),
    mc(0x12, "MC_ETRR0").kept_until(ResetKind::PowerOn),
    mc(0x14, "MC_ETRR1").kept_until(ResetKind::PowerOn),
    mc(0x16, "MC_ETRR2").kept_until(ResetKind::PowerOn),
    mc(0x18, "MC_ETRR3").kept_until(ResetKind::PowerOn),
    mc(0x1A, "MC_ETRR4").kept_until(ResetKind::PowerOn),
    mc(0xEE, "MC_ALMSRCS").writable(SV | SE | P | WHOLE, 0x3F),
    mc(0xF0, "MC_FAULTSTS")
        .writable(SV | SE | P | WHOLE, 0)
        .reset(1)
        .kept_until(ResetKind::System),
    mc(0xF2, "MC_ERRINFO0").kept_until(ResetKind::PowerOn),
    mc(0xF4, "MC_ERRINFO1").kept_until(ResetKind::PowerOn),
    mc(0xF6, "MC_ERRINFO2").kept_until(ResetKind::PowerOn),
    mc(0xF8, "MC_ERRINFO3").kept_until(ResetKind::PowerOn),
    mc(0xFA, "MC_ERRINFO4").kept_until(ResetKind::PowerOn),
];
const DATA: std::ops::Range<u32> = 0x60..0xE6;

/// Numbers of the test controllers that exist, as in IfxMtu_MbistSel.
pub const TC33X_MEMORIES: &[u8] = &[0, 1, 2, 3, 4, 34, 41, 62, 63, 66, 68, 70, 77, 78];
pub const TC36X_MEMORIES: &[u8] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 34, 35, 41, 53, 55, 57, 58, 59, 60, 62, 63, 65, 66, 68, 70, 77,
    78, 82, 83,
];
pub const TC37X_MEMORIES: &[u8] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 34, 35, 38, 41, 42, 53, 55, 57, 58, 59, 60,
    62, 63, 65, 66, 68, 70, 77, 78, 82, 83,
];
pub const TC38X_MEMORIES: &[u8] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 30, 34, 35, 38, 41, 42,
    53, 54, 55, 56, 57, 58, 59, 60, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 77, 78, 82, 83,
];
pub const TC39X_MEMORIES: &[u8] = &[
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
    26, 27, 28, 29, 30, 31, 32, 34, 35, 38, 39, 41, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54,
    55, 56, 57, 58, 59, 60, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 77, 78, 82, 83, 84, 85, 88, 89,
    90, 91, 92, 93, 94, 95,
];

const START: u32 = 1;
const DIR: u32 = 1 << 3;
const CLEAR: u32 = 1 << 15;
/// USERED, which the driver always sets.
const USERED: u32 = 1 << 14;

/// The memory test unit.
///
/// `Effect::Frame` on [`Mtu::CLEAR_CHANNEL`] asks the device to fill a memory with zeros. Its
/// single byte is the number of the test controller. Operations end at once.
#[derive(Clone, Debug)]
pub struct Mtu {
    regs: RegisterBlock,
    memories: &'static [u8],
}

impl Mtu {
    pub const CLEAR_CHANNEL: u16 = 0;

    pub fn new(memories: &'static [u8]) -> Self {
        let common = Common {
            clock: Some(0),
            enable: [Some(0xFC), None],
        };
        Mtu {
            regs: RegisterBlock::new("MTU", TABLE, common),
            memories,
        }
    }

    /// Refuses the offsets of missing controllers and of the data registers.
    fn reachable(&self, offset: u32, width: Width, access: Access) -> Result<(), BusError> {
        let Some(inner) = offset.checked_sub(CONTROLLERS) else {
            return Ok(());
        };
        let exists = |m: &u8| u32::from(*m) == inner / STRIDE;
        if !self.memories.iter().any(exists) {
            return Err(denied(offset, access, width));
        }
        if DATA.contains(&(inner % STRIDE)) {
            let what = "MTU_MC_RDBFL: the raw memory words with ECC are not modeled";
            return Err(unsupported(offset, access, width, what.into()));
        }
        Ok(())
    }

    /// Runs the operation that a rising START selects.
    fn start(&mut self, index: u32, control: u32, ctx: &mut Ctx) -> Result<(), String> {
        let at = index * STRIDE;
        let selected = self.regs.get(MEMTEST + index / 32 * 4) >> (index % 32) & 1 != 0;
        if !selected {
            return Err("an operation without the MEMTEST bit".into());
        }
        let get = |offset| self.regs.get(offset + at);
        let setup = (get(CONFIG0), get(CONFIG1), get(RANGE) >> 15);
        match control & !USERED {
            c if c == START | CLEAR => {
                ctx.push(Effect::Frame {
                    channel: Self::CLEAR_CHANNEL,
                    bytes: vec![index as u8],
                });
                Ok(())
            }
            // A single read, and the non-destructive inversion test. Neither changes the
            // memory, and a memory without faults passes.
            c if c == START | DIR && matches!(setup, (0x1001, 0, 0) | (0x4005, 0x5008, _)) => {
                Ok(())
            }
            _ => Err("this memory test is not modeled".into()),
        }
    }
}

impl Peripheral for Mtu {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, _name: &str) -> Option<IrqLine> {
        None
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Spb]
    }
    fn reset(&mut self, kind: ResetKind, _ctx: &mut Ctx) {
        self.regs.reset(kind);
    }
    fn read(&mut self, offset: u32, width: Width, ctx: &mut Ctx) -> Result<u32, BusError> {
        self.reachable(offset, width, Access::Read)?;
        self.regs.read(offset, width, ctx.requester())
    }
    fn write(
        &mut self,
        offset: u32,
        width: Width,
        data: u32,
        ctx: &mut Ctx,
    ) -> Result<(), BusError> {
        self.reachable(offset, width, Access::Write)?;
        let w = self.regs.check(offset, width, data, ctx.requester())?;
        match w.offset.wrapping_sub(w.index * STRIDE) {
            MCONTROL if w.value & START != 0 && self.regs.get(w.offset) & START == 0 => {
                self.start(w.index, w.value, ctx).map_err(|what| {
                    unsupported(offset, Access::Write, width, format!("MTU: {what}"))
                })?;
            }
            // Status bits stay set where software writes 1, and TRC clears the tracking.
            ECCD => {
                let kept = self.regs.get(w.offset) & (w.value | 0x83E0);
                self.regs.set(w.offset, kept);
                if w.value & 1 << 4 != 0 {
                    self.regs.assign(w.offset, 0x83E0, 0);
                    for i in 0..5 {
                        self.regs.set(ETRR + w.index * STRIDE + i * 2, 0);
                    }
                }
            }
            FAULTSTS => {
                let kept = self.regs.get(w.offset) & w.value;
                self.regs.set(w.offset, kept);
            }
            _ => {}
        }
        self.regs.store(w);
        Ok(())
    }
    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        self.reachable(offset, width, Access::Read).ok()?;
        self.regs.peek(offset, width)
    }
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }
    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::*;
        vec![
            capability(
                "MTU memory clear",
                Modeled,
                "the sequence of IfxMtu_clearSram. It takes no time",
            ),
            capability(
                "MTU memory tests",
                Partial,
                "the non-destructive inversion test passes. Checkerboard, March and raw data \
                 access stop the simulation",
            ),
            capability(
                "MTU error flags",
                Partial,
                "the flags after a system reset can be read and cleared. No memory error is \
                 tracked. The family manual is not available locally",
            ),
            capability("MTU cache mapping", Unsupported, "MEMMAP cannot change"),
        ]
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
    use tricore_memory::BusErrorKind;

    const DMA: u32 = 41;
    const MC: u32 = CONTROLLERS + DMA * STRIDE;

    struct Bench(Mtu, Vec<Effect>);
    impl Bench {
        fn new() -> Self {
            let mut b = Bench(Mtu::new(TC37X_MEMORIES), Vec::new());
            b.write(0, Width::Word, 0).unwrap();
            b
        }
        fn write(&mut self, at: u32, width: Width, v: u32) -> Result<(), BusError> {
            let mut ctx = Ctx::new(SimTime::ZERO);
            let r = self.0.write(at, width, v, &mut ctx);
            self.1.extend(ctx.into_effects());
            r
        }
        fn half(&mut self, at: u32, v: u32) {
            self.write(MC + at, Width::Half, v).unwrap();
        }
        fn get(&mut self, at: u32, width: Width) -> u32 {
            self.0
                .read(at, width, &mut Ctx::new(SimTime::ZERO))
                .unwrap()
        }
    }

    /// The register traffic of MTU_MBIST_1_KIT_TC375_LK without error injection.
    #[test]
    fn the_example_clears_and_tests_the_dma_memory() {
        let mut b = Bench::new();
        assert_eq!(b.get(MC + 0x10, Width::Half), 5);
        assert_eq!(b.get(MC + 0xF0, Width::Half), 1);
        b.half(0x10, 4);
        b.half(0x10, 0);
        b.half(0xF0, 0);
        b.half(0x10, 1 << 4);
        assert_eq!(b.get(MC + 0x10, Width::Half), 0);
        assert_eq!(b.get(MC + 0xF0, Width::Half), 0);

        b.write(0x14, Width::Word, 1 << 9).unwrap();
        b.half(4, 0xC001);
        b.half(4, 0xC000);
        let clear = Effect::Frame {
            channel: 0,
            bytes: vec![41],
        };
        assert_eq!(b.1, [clear]);
        assert_eq!(b.get(0x54, Width::Word) >> 9 & 1, 1);

        b.half(4, 0x4008);
        b.half(0, 0x1001);
        b.half(2, 0);
        b.half(8, 0);
        b.half(4, 0x4009);
        b.half(4, 0x4008);
        b.half(0, 0x4005);
        b.half(2, 0x5008);
        b.half(8, 0xFF80);
        b.half(4, 0x4009);
        b.half(4, 0x4008);
        assert_eq!(b.get(MC + 6, Width::Half), 1);
        assert_eq!(b.1.len(), 1);
    }

    #[test]
    fn other_tests_and_missing_controllers_are_refused() {
        let mut b = Bench::new();
        b.write(0x14, Width::Word, 1 << 9).unwrap();
        let test = b.write(MC + 4, Width::Half, 0x4001).unwrap_err();
        let data = b.write(MC + 0x60, Width::Half, 1).unwrap_err();
        for e in [test, data] {
            assert!(matches!(e.kind, BusErrorKind::Unsupported { .. }));
        }
        let missing = b.write(CONTROLLERS + 15 * STRIDE, Width::Half, 0);
        assert_eq!(missing.unwrap_err().kind, BusErrorKind::Denied);
        let wide = b.write(MC, Width::Word, 0);
        assert_eq!(wide.unwrap_err().kind, BusErrorKind::Denied);
    }
}
