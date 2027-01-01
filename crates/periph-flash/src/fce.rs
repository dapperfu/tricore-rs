//! Flexible CRC engine: eight channels that each use one of four CRC kernels.
use crate::registers::{Common, Register, RegisterBlock, guard::*, word};
use crate::support::{capability, load, save, unsupported};
use sim_periph::{
    Capability, CapabilityStatus, Clock, Ctx, IrqLine, Peripheral, Port, ResetKind, StateError,
};
use tricore_memory::{Access, BusError, Width};

const ID: u32 = 0x08;
const CHSTS: u32 = 0x20;
const KRSTCLR: u32 = 0xEC;
const KRST1: u32 = 0xF0;
const KRST0: u32 = 0xF4;
const IR: u32 = 0x100;
const RES: u32 = 0x104;
const CFG: u32 = 0x108;
const STS: u32 = 0x10C;
const LENGTH: u32 = 0x110;
const CHECK: u32 = 0x114;
const CRC: u32 = 0x118;
const CTR: u32 = 0x11C;
const CHANNELS: u32 = 8;
const STRIDE: u32 = 0x20;

const TABLE: &[Register] = &[
    word(0x00, "CLC").writable(SV | E | P, 1).reset(3),
    word(ID, "ID").unsupported("the identification value is not in the local manuals"),
    word(CHSTS, "CHSTS"),
    word(KRSTCLR, "KRSTCLR").writable(SV | E | P, 0),
    word(KRST1, "KRST1").writable(SV | E | P, 1),
    word(KRST0, "KRST0").writable(SV | E | P, 1),
    word(0xF8, "ACCEN1").writable(SV | SE, 0),
    word(0xFC, "ACCEN0").writable(SV | SE, !0).reset(!0),
    word(IR, "IR").writable(P, !0).row(CHANNELS, STRIDE),
    word(RES, "RES").row(CHANNELS, STRIDE),
    word(CFG, "CFG")
        .writable(P | E | SV, 0x000F_0F3F)
        .reset(0x700)
        .row(CHANNELS, STRIDE),
    word(STS, "STS").writable(P, 0).row(CHANNELS, STRIDE),
    word(LENGTH, "LENGTH").writable(P, 0).row(CHANNELS, STRIDE),
    word(CHECK, "CHECK").writable(P, 0).row(CHANNELS, STRIDE),
    word(CRC, "CRC").writable(P, 0).row(CHANNELS, STRIDE),
    word(CTR, "CTR").writable(P, 7).row(CHANNELS, STRIDE),
];

/// Software writes this to LENGTH and CHECK before each new value.
const MAGIC: u32 = 0xFACE_CAFE;

const CCE: u32 = 1 << 4;
const ALR: u32 = 1 << 5;
const REFIN: u32 = 1 << 8;
const REFOUT: u32 = 1 << 9;
const XSEL: u32 = 1 << 10;
const BYTESWAP: u32 = 1 << 11;
const KERNEL: u32 = 0xF << 16;

const CMF: u32 = 1;
const CEF: u32 = 1 << 1;
const LEF: u32 = 1 << 2;
const BEF: u32 = 1 << 3;

const FORCE_MISMATCH: u32 = 1;
const FORCE_CONFIG: u32 = 0b110;

/// A CRC kernel. The input width equals the CRC width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Kernel {
    pub bits: u32,
    pub polynomial: u32,
}

/// CRC-32 (IEEE 802.3), CRC-32P4 (AUTOSAR), CRC-16-CCITT and CRC-8-SAE J1850. The published
/// results of the FCE code examples confirm numbers 0, 2 and 3.
pub const KERNELS: [Kernel; 4] = [
    Kernel {
        bits: 32,
        polynomial: 0x04C1_1DB7,
    },
    Kernel {
        bits: 32,
        polynomial: 0xF4AC_FB13,
    },
    Kernel {
        bits: 16,
        polynomial: 0x1021,
    },
    Kernel {
        bits: 8,
        polynomial: 0x1D,
    },
];

impl Kernel {
    fn mask(self) -> u32 {
        u32::MAX >> (32 - self.bits)
    }
    /// Takes one byte into the CRC register.
    pub fn step(self, crc: u32, byte: u8) -> u32 {
        let top = 1 << (self.bits - 1);
        (0..8).fold(crc ^ u32::from(byte) << (self.bits - 8), |crc, _| {
            let carry = if crc & top != 0 { self.polynomial } else { 0 };
            crc << 1 & self.mask() ^ carry
        })
    }
    /// Takes one input word, most significant byte first unless `cfg` swaps the bytes.
    fn word(self, crc: u32, data: u32, cfg: u32) -> u32 {
        let bytes = (data << (32 - self.bits)).to_be_bytes();
        let mut bytes = bytes[..self.bits as usize / 8].to_vec();
        if cfg & BYTESWAP != 0 {
            bytes.reverse();
        }
        bytes.into_iter().fold(crc, |crc, b| {
            self.step(
                crc,
                if cfg & REFIN != 0 {
                    b.reverse_bits()
                } else {
                    b
                },
            )
        })
    }
    /// The RES value for a CRC register value.
    fn result(self, crc: u32, cfg: u32) -> u32 {
        let crc = if cfg & REFOUT != 0 {
            crc.reverse_bits() >> (32 - self.bits)
        } else {
            crc
        };
        crc ^ if cfg & XSEL != 0 { self.mask() } else { 0 }
    }
}

/// State of a channel outside of its registers.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
struct Channel {
    /// The value that LENGTH takes again with automatic reload.
    length: u32,
    length_open: bool,
    check_open: bool,
}

/// Purpose: Calculate CRC signatures on the register interface of the FCE.
/// Rationale: A result appears with the write of its input. The two clock cycles that hardware
/// needs are not visible, because the driver reads the result twice.
/// Assumptions: The register text of the family manual is not available locally. The flags are
/// cleared by writing 1, as in the same module of the XMC4000 family. CFG resets to 700H there.
/// iLLD writes 0 to clear them, which then has no effect.
/// Constraints: LENGTH and CHECK values without the preceding magic word are unsupported. The
/// redundant register copies exist only as far as CTR can force a mismatch.
/// Requirements: None
/// Plans: 80@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: Infineon AURIX TC37x User's Manual Appendix V2.0.0, 17.2; iLLD IfxFce_Crc.c
#[derive(Clone, Debug)]
pub struct Fce {
    regs: RegisterBlock,
    channels: [Channel; CHANNELS as usize],
}

impl Default for Fce {
    fn default() -> Self {
        Self::new()
    }
}

impl Fce {
    pub fn new() -> Self {
        let common = Common {
            clock: Some(0),
            enable: [Some(0xFC), None],
        };
        Fce {
            regs: RegisterBlock::new("FCE", TABLE, common),
            channels: Default::default(),
        }
    }

    fn kernel(&self, at: u32) -> Option<Kernel> {
        let number = (self.regs.get(CFG + at) & KERNEL) >> 16;
        KERNELS.get(number as usize).copied()
    }

    fn update_result(&mut self, at: u32) {
        if let Some(kernel) = self.kernel(at) {
            let result = kernel.result(self.regs.get(CRC + at), self.regs.get(CFG + at));
            self.regs.set(RES + at, result);
        }
    }

    fn raise(&mut self, at: u32, flag: u32, ctx: &mut Ctx) {
        self.regs.assign(STS + at, flag, flag);
        if self.regs.get(CFG + at) & flag != 0 {
            ctx.service(IrqLine(0));
        }
        self.update_pending();
    }

    fn update_pending(&mut self) {
        let pending = (0..CHANNELS)
            .filter(|i| {
                let at = i * STRIDE;
                self.regs.get(STS + at) & self.regs.get(CFG + at) & 0xF != 0
            })
            .fold(0, |all, i| all | 1 << i);
        self.regs.set(CHSTS, pending);
    }

    fn input(&mut self, at: u32, mask: u32, data: u32, ctx: &mut Ctx) {
        let Some(kernel) = self.kernel(at) else {
            return;
        };
        if mask & kernel.mask() != kernel.mask() {
            return self.raise(at, BEF, ctx);
        }
        let cfg = self.regs.get(CFG + at);
        let checked = cfg & CCE != 0;
        let length = self.regs.get(LENGTH + at);
        if checked && length == 0 {
            self.raise(at, LEF, ctx);
        }
        let crc = kernel.word(self.regs.get(CRC + at), data & kernel.mask(), cfg);
        self.regs.set(CRC + at, crc);
        self.update_result(at);
        if !checked || length == 0 {
            return;
        }
        self.regs.set(LENGTH + at, length - 1);
        if length > 1 {
            return;
        }
        let differs = self.regs.get(RES + at) != self.regs.get(CHECK + at) & kernel.mask();
        if differs || self.regs.get(CTR + at) & FORCE_MISMATCH != 0 {
            self.raise(at, CMF, ctx);
        }
        if cfg & ALR != 0 {
            let reload = self
                .channels
                .get((at / STRIDE) as usize)
                .map_or(0, |c| c.length);
            self.regs.set(LENGTH + at, reload);
        }
    }

    /// A write to LENGTH or CHECK. Returns false when the magic word did not come first.
    fn guarded(&mut self, register: u32, index: u32, value: u32) -> bool {
        let Some(channel) = self.channels.get_mut(index as usize) else {
            return false;
        };
        let open = if register == LENGTH {
            &mut channel.length_open
        } else {
            &mut channel.check_open
        };
        if value == MAGIC {
            *open = true;
        } else if std::mem::take(open) {
            let mut value = value;
            if register == LENGTH {
                value &= 0xFFFF;
                channel.length = value;
            }
            self.regs.set(register + index * STRIDE, value);
        } else {
            return false;
        }
        true
    }

    fn kernel_reset(&mut self) {
        self.regs.reset_from(IR);
        self.regs.set(CHSTS, 0);
        self.channels = Default::default();
        self.update_results();
    }

    fn update_results(&mut self) {
        for i in 0..CHANNELS {
            self.update_result(i * STRIDE);
        }
    }
}

impl Peripheral for Fce {
    fn port(&self, _name: &str) -> Option<Port> {
        None
    }
    fn irq_line(&self, name: &str) -> Option<IrqLine> {
        (name == "SRC_FCE").then_some(IrqLine(0))
    }
    fn clocks(&self) -> Vec<Clock> {
        vec![Clock::Spb]
    }

    fn reset(&mut self, kind: ResetKind, _ctx: &mut Ctx) {
        if kind == ResetKind::Module {
            return self.kernel_reset();
        }
        self.regs.reset(kind);
        self.channels = Default::default();
        self.update_results();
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
        let refuse = |what: &str| unsupported(offset, Access::Write, width, what.into());
        let w = self.regs.check(offset, width, data, ctx.requester())?;
        let at = w.index * STRIDE;
        let register = w.offset - at;
        match register {
            CFG if (w.value & w.mask & KERNEL) >> 16 >= KERNELS.len() as u32 => {
                return Err(refuse("FCE_CFG: kernels 4 to 15 are not described locally"));
            }
            LENGTH | CHECK => {
                if w.mask != u32::MAX || !self.guarded(register, w.index, w.value) {
                    return Err(refuse(
                        "FCE: LENGTH and CHECK without 0xFACECAFE as the write before",
                    ));
                }
                return Ok(());
            }
            _ => self.regs.store(w),
        }
        match register {
            KRST0 | KRST1 if self.regs.get(KRST0) & self.regs.get(KRST1) & 1 != 0 => {
                self.regs.set(KRST0, 2);
                self.regs.set(KRST1, 0);
                self.kernel_reset();
            }
            KRSTCLR if w.value & 1 != 0 => self.regs.assign(KRST0, 2, 0),
            IR => self.input(at, w.mask, w.value, ctx),
            CFG => {
                self.update_result(at);
                self.update_pending();
            }
            CRC => {
                let limit = self.kernel(at).map_or(0, Kernel::mask);
                self.regs.assign(CRC + at, w.mask & limit, w.value);
                self.update_result(at);
            }
            STS => {
                self.regs.assign(STS + at, w.value & 0xF, 0);
                self.update_pending();
            }
            CTR if w.value & FORCE_CONFIG != 0 => self.raise(at, CEF, ctx),
            _ => {}
        }
        Ok(())
    }

    fn peek(&self, offset: u32, width: Width) -> Option<u32> {
        self.regs.peek(offset, width)
    }
    /// Every register changes only by writes.
    fn steady(&self, _offset: u32, _width: Width) -> bool {
        true
    }

    fn capabilities(&self) -> Vec<Capability> {
        use CapabilityStatus::*;
        vec![
            capability(
                "FCE kernels 0 to 3",
                Modeled,
                "CRC-32, CRC-16 and CRC-8 agree with the published example results. Kernel 1 as \
                 CRC-32P4 has no local source",
            ),
            capability(
                "FCE length, check and interrupt flags",
                Partial,
                "family manual not available locally: flag clearing by writing 1 and the CFG \
                 reset value come from the XMC4000 variant of the module",
            ),
            capability(
                "FCE redundant registers",
                Partial,
                "a configuration error comes only from CTR.FRM_CFG and CTR.FRM_CHECK",
            ),
            capability("FCE_ID", Unsupported, "family manual not available locally"),
        ]
    }

    fn save(&self) -> Vec<u8> {
        save(&self.regs, &self.channels)
    }
    fn load(&mut self, state: &[u8]) -> Result<(), StateError> {
        self.channels = load(&mut self.regs, state)?;
        Ok(())
    }
}
