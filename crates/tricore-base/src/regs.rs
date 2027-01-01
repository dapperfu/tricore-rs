use serde::{Deserialize, Serialize};

/// Program status word, kept as the register value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Psw(pub u32);

macro_rules! bit {
    ($(#[$doc:meta])* $get:ident, $set:ident, $bit:literal) => {
        $(#[$doc])*
        pub const fn $get(self) -> bool {
            self.0 >> $bit & 1 != 0
        }
        pub fn $set(&mut self, on: bool) {
            self.0 = self.0 & !(1 << $bit) | u32::from(on) << $bit;
        }
    };
}

impl Psw {
    /// Value after reset: call depth counting on, interrupt stack, supervisor, GW set.
    pub const RESET: Self = Psw(0x0000_0B80);

    bit!(c, set_c, 31);
    bit!(v, set_v, 30);
    bit!(sv, set_sv, 29);
    bit!(av, set_av, 28);
    bit!(sav, set_sav, 27);
    bit!(
        /// Interrupt stack in use.
        is, set_is, 9);
    bit!(
        /// Write permission for the global address registers A0, A1, A8 and A9.
        gw, set_gw, 8);
    bit!(
        /// Call depth counting enabled.
        cde, set_cde, 7);

    /// I/O privilege: 0 is user 0, 1 is user 1, 2 is supervisor.
    pub const fn io(self) -> u32 {
        self.0 >> 10 & 3
    }
    pub fn set_io(&mut self, io: u32) {
        self.0 = self.0 & !(3 << 10) | (io & 3) << 10;
    }
    /// Call depth counter with its length prefix.
    pub const fn cdc(self) -> u32 {
        self.0 & 0x7F
    }
    pub fn set_cdc(&mut self, cdc: u32) {
        self.0 = self.0 & !0x7F | cdc & 0x7F;
    }
    /// Protection register set, three bits with PRS[2] in bit 15.
    pub const fn prs(self) -> u32 {
        self.0 >> 12 & 3 | (self.0 >> 15 & 1) << 2
    }
    pub fn set_prs(&mut self, prs: u32) {
        self.0 = self.0 & !(3 << 12 | 1 << 15) | (prs & 3) << 12 | (prs >> 2 & 1) << 15;
    }

    /// Purpose: Set V and AV, and make SV and SAV sticky.
    /// Requirements: None
    /// Plans: 37@plans/20270101_152202_faster-cpu-execution.md
    pub fn set_overflow(&mut self, v: bool, av: bool) {
        let v = if v { 1 << 30 | 1 << 29 } else { 0 };
        let av = if av { 1 << 28 | 1 << 27 } else { 0 };
        self.0 = self.0 & !(1 << 30 | 1 << 28) | v | av;
    }
}

/// Interrupt control register, kept as the register value (TC1.6.2 layout).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Icr(pub u32);

impl Icr {
    bit!(ie, set_ie, 15);
    /// Current CPU priority number.
    pub const fn ccpn(self) -> u32 {
        self.0 & 0xFF
    }
    pub fn set_ccpn(&mut self, n: u32) {
        self.0 = self.0 & !0xFF | n & 0xFF;
    }
    /// Pending interrupt priority number.
    pub const fn pipn(self) -> u32 {
        self.0 >> 16 & 0xFF
    }
    pub fn set_pipn(&mut self, n: u32) {
        self.0 = self.0 & !(0xFF << 16) | (n & 0xFF) << 16;
    }
}

/// General registers and the core registers that instructions use directly.
///
/// While an instruction executes, `pc` is the address of that instruction.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Regs {
    pub d: [u32; 16],
    pub a: [u32; 16],
    pub pc: u32,
    pub psw: Psw,
    pub pcxi: u32,
    pub fcx: u32,
    pub lcx: u32,
    pub isp: u32,
    pub icr: Icr,
    pub biv: u32,
    pub btv: u32,
    pub syscon: u32,
    pub compat: u32,
}

impl Regs {
    /// Extended data register E[n]. The low bit of `n` is ignored.
    pub fn e(&self, n: u8) -> u64 {
        let n = usize::from(n & 14);
        u64::from(self.d[n]) | u64::from(self.d[n + 1]) << 32
    }
    pub fn set_e(&mut self, n: u8, value: u64) {
        let n = usize::from(n & 14);
        self.d[n] = value as u32;
        self.d[n + 1] = (value >> 32) as u32;
    }
    /// Extended address register P[n].
    pub fn p(&self, n: u8) -> u64 {
        let n = usize::from(n & 14);
        u64::from(self.a[n]) | u64::from(self.a[n + 1]) << 32
    }
    pub fn set_p(&mut self, n: u8, value: u64) {
        let n = usize::from(n & 14);
        self.a[n] = value as u32;
        self.a[n + 1] = (value >> 32) as u32;
    }
}
