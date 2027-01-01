use crate::cache::{DecodeCache, physical};
use crate::csfr;
use crate::system::{System, asynchronous, dstr};
use tricore_base::{Env, Regs, Trap, TrapClass};
use tricore_memory::{Access, Attrs, Bus, BusError, BusErrorKind, BusResponse, Width};

/// Invalid memory address.
const MEM: Trap = Trap::new(TrapClass::Instruction, 5);
/// Data access synchronous error.
const DSE: Trap = Trap::new(TrapClass::Bus, 2);
/// Program memory integrity error.
const PIE: Trap = Trap::new(TrapClass::Bus, 5);
/// Free context list underflow, which also covers every error during a context operation.
const FCU: Trap = Trap::new(TrapClass::Context, 4);
const PERIPHERAL_ACCESS: Trap = Trap::new(TrapClass::Protection, 5);
const NULL_ADDRESS: Trap = Trap::new(TrapClass::Protection, 6);

/// Flags of PSTR.
mod pstr {
    pub const FRE: u32 = 1 << 0;
    pub const FBE: u32 = 1 << 2;
    pub const FPE: u32 = 1 << 12;
}

/// Offset in a segment.
const OFFSET: u32 = 0x0FFF_FFFF;

/// Segments E and F, as PMA2 identifies them.
const fn peripheral(addr: u32) -> bool {
    addr >> 28 >= 0xE
}

/// The environment of one instruction.
///
/// Purpose: Apply the access rules of the CPU and turn bus errors into traps.
/// Rationale: A load waits for its data, so its error is synchronous. A store does not wait, so
/// its error arrives later as an asynchronous trap.
/// Assumptions: The architecture manual is not available locally. The order of the checks (null
/// address, peripheral privilege, protection, alignment, memory map), the protection of
/// peripheral addresses by the data ranges, and FCU for every failing context access rest on
/// the author's knowledge of it.
/// Constraints: The base of an address is not visible here, so the segments of the base and of
/// the effective address are not compared (DSTR.SDE).
/// Requirements: None
/// Plans: 45@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: iLLD TC3xx, Cpu/Trap/IfxCpu_Trap.h
/// Reference: Infineon TriCore EABI v2.3, 2.1.5.1, for halfword alignment of words
pub(crate) struct CoreEnv<'a, B: Bus + ?Sized> {
    pub sys: &'a mut System,
    pub bus: &'a mut B,
    pub code: &'a mut DecodeCache,
}

impl<B: Bus + ?Sized> CoreEnv<'_, B> {
    fn attrs(&self, regs: &Regs, locked: bool) -> Attrs {
        Attrs {
            master: self.sys.config.master,
            supervisor: self.sys.supervisor(regs),
            locked,
        }
    }

    /// Checks a data access and returns its bus address. The common case is the local DSPR.
    #[inline]
    fn data(
        &mut self,
        regs: &Regs,
        addr: u32,
        len: u32,
        access: Access,
        alignment: u32,
    ) -> Result<u32, Trap> {
        let dspr = self.sys.config.dspr();
        if addr >> 28 == 0xD
            && addr & (alignment - 1) == 0
            && dspr.holds(addr & OFFSET, len)
            && !self.sys.protected(regs)
        {
            return Ok(dspr.base + (addr & OFFSET));
        }
        self.check(regs, addr, len, access, alignment)
    }

    fn check(
        &mut self,
        regs: &Regs,
        addr: u32,
        len: u32,
        access: Access,
        alignment: u32,
    ) -> Result<u32, Trap> {
        if addr == 0 {
            return Err(NULL_ADDRESS);
        }
        if peripheral(addr) && regs.psw.io() == 0 {
            return Err(PERIPHERAL_ACCESS);
        }
        if self.sys.protected(regs) {
            self.protect(regs, addr, len, access)?;
        }
        if !addr.is_multiple_of(alignment) {
            return Err(self.sys.data_trap(dstr::ALN, addr, Trap::ALN));
        }
        let last = addr.wrapping_add(len - 1);
        if (addr ^ last) >> 28 != 0 {
            return Err(self.sys.data_trap(dstr::SCE, addr, MEM));
        }
        if self.sys.config.csfr().contains(addr) {
            return Err(self.sys.data_trap(dstr::CAC, addr, MEM));
        }
        let (view, flag) = match addr >> 28 {
            0xD => (self.sys.config.dspr(), dstr::SRE),
            0xC => (self.sys.config.pspr(), dstr::GAE),
            _ => return Ok(addr),
        };
        if view.holds(addr & OFFSET, len) {
            Ok(view.base + (addr & OFFSET))
        } else {
            Err(self.sys.data_trap(flag, addr, DSE))
        }
    }

    fn protect(&mut self, regs: &Regs, addr: u32, len: u32, access: Access) -> Result<(), Trap> {
        let set = regs.psw.prs();
        let trap = |tin| Trap::new(TrapClass::Protection, tin);
        match self.sys.protection.allows(set, access, addr, len) {
            Some(true) => Ok(()),
            Some(false) => Err(match access {
                Access::Read => self.sys.data_trap(dstr::MPE, addr, trap(2)),
                Access::Write => self.sys.data_trap(dstr::MPE, addr, trap(3)),
                Access::Fetch => trap(4),
            }),
            None => Err(Trap::Unsupported(format!("protection set {set}"))),
        }
    }

    /// Offset in the register block of this CPU. The bus cannot serve it during an instruction of
    /// the same CPU.
    #[inline]
    fn own_register(&self, target: u32) -> Option<u32> {
        let own = self.sys.config.sfr();
        (peripheral(target) && own.contains(target)).then(|| target - own.base)
    }
    fn read_own(&self, offset: u32, addr: u32, width: Width) -> Result<BusResponse, BusError> {
        let word = |offset| self.sys.module.read(offset).map(u64::from);
        let data = match width {
            Width::Word => word(offset),
            Width::Double => word(offset).and_then(|low| Ok(low | word(offset + 4)? << 32)),
            _ => Err(BusErrorKind::Denied),
        };
        let response = |data| BusResponse {
            data,
            wait_states: 0,
        };
        data.map(response).map_err(|kind| BusError {
            addr,
            access: Access::Read,
            width,
            kind,
        })
    }
    fn write_own(
        &mut self,
        offset: u32,
        addr: u32,
        width: Width,
        data: u64,
    ) -> Result<BusResponse, BusError> {
        let module = &mut self.sys.module;
        let done = match width {
            Width::Word => module.write(offset, data as u32),
            Width::Double => module
                .write(offset, data as u32)
                .and_then(|()| module.write(offset + 4, (data >> 32) as u32)),
            _ => Err(BusErrorKind::Denied),
        };
        let fail = |kind| BusError {
            addr,
            access: Access::Write,
            width,
            kind,
        };
        done.map(|()| BusResponse::default()).map_err(fail)
    }

    /// Purpose: Find the bus address of an access that no rule can refuse, in memory outside of
    /// segment 0.
    /// Requirements: None
    /// Plans: 38@plans/20270101_152202_faster-cpu-execution.md
    #[inline(always)]
    fn plain(&self, regs: &Regs, addr: u32, width: Width) -> Option<u32> {
        let odd = addr & 1 != 0 && width != Width::Byte;
        if odd || self.sys.protected(regs) {
            return None;
        }
        match addr >> 28 {
            0xD => {
                let dspr = self.sys.config.dspr();
                let offset = addr & OFFSET;
                dspr.holds(offset, width.bytes())
                    .then(|| dspr.base + offset)
            }
            0 | 0xC.. => None,
            _ => Some(addr),
        }
    }
    /// Bus address of a whole context save area.
    fn area(&self, addr: u32) -> Option<u32> {
        let dspr = self.sys.config.dspr();
        match addr >> 28 {
            0xD if dspr.holds(addr & OFFSET, 64) => Some(dspr.base + (addr & OFFSET)),
            0xC..=0xF => None,
            _ => Some(addr),
        }
    }

    #[inline(never)]
    fn long_read(&mut self, regs: &Regs, addr: u32, width: Width) -> Result<u64, Trap> {
        let alignment = alignment(addr, width);
        let target = self.data(regs, addr, width.bytes(), Access::Read, alignment)?;
        let attrs = self.attrs(regs, false);
        self.load(addr, target, width, attrs)
    }
    #[inline(never)]
    fn long_write(&mut self, regs: &Regs, addr: u32, width: Width, data: u64) -> Result<(), Trap> {
        let alignment = alignment(addr, width);
        let target = self.data(regs, addr, width.bytes(), Access::Write, alignment)?;
        let attrs = self.attrs(regs, false);
        self.store(addr, target, width, data, attrs)
    }

    fn load(&mut self, addr: u32, target: u32, width: Width, attrs: Attrs) -> Result<u64, Trap> {
        let result = match self.own_register(target) {
            Some(offset) => self.read_own(offset, target, width),
            None => self.bus.read(target, width, Access::Read, attrs),
        };
        let error = match result {
            Ok(response) => return Ok(response.data),
            Err(error) => error,
        };
        match error.kind {
            BusErrorKind::Unsupported { .. } => Err(Trap::Bus(error)),
            BusErrorKind::DataError => {
                // The load completes with the damaged data, and the trap follows.
                self.sys.integrity_error(Access::Read, target);
                self.sys.asynchronous |= asynchronous::DIE;
                Ok(self.bus.peek(target, width).unwrap_or(0))
            }
            BusErrorKind::Unmapped | BusErrorKind::Denied => {
                Err(self.sys.data_trap(dstr::LBE, addr, DSE))
            }
        }
    }

    fn store(
        &mut self,
        addr: u32,
        target: u32,
        width: Width,
        data: u64,
        attrs: Attrs,
    ) -> Result<(), Trap> {
        let result = match self.own_register(target) {
            Some(offset) => self.write_own(offset, target, width, data),
            None => self.bus.write(target, width, data & width.mask(), attrs),
        };
        match result {
            Ok(_) => self.code.written(physical(target), width.bytes()),
            Err(error) if matches!(error.kind, BusErrorKind::Unsupported { .. }) => {
                return Err(Trap::Bus(error));
            }
            Err(_) => self.sys.store_error(addr),
        }
        Ok(())
    }

    /// Bus address of a word of a context save area.
    fn context(&mut self, addr: u32) -> Result<(u32, Attrs), Trap> {
        let attrs = Attrs::supervisor(self.sys.config.master);
        let dspr = self.sys.config.dspr();
        match addr >> 28 {
            0xD if dspr.holds(addr & OFFSET, 4) => Ok((dspr.base + (addr & OFFSET), attrs)),
            0xC..=0xF => Err(self.sys.data_trap(dstr::CLE, addr, FCU)),
            _ => Ok((addr, attrs)),
        }
    }
    fn context_error(&mut self, addr: u32, error: BusError) -> Trap {
        match error.kind {
            BusErrorKind::Unsupported { .. } => Trap::Bus(error),
            _ => self.sys.data_trap(dstr::LBE, addr, FCU),
        }
    }

    /// Checks the address of an instruction halfword and returns its bus address.
    #[inline]
    pub fn code_address(&mut self, regs: &Regs, addr: u32) -> Result<u32, Trap> {
        if self.sys.protected(regs) {
            self.protect(regs, addr, 2, Access::Fetch)?;
        }
        let view = match addr >> 28 {
            0xC => self.sys.config.pspr(),
            0xD => self.sys.config.dspr(),
            0xE | 0xF => return Err(self.sys.fetch_trap(pstr::FPE)),
            _ => return Ok(addr),
        };
        if view.holds(addr & OFFSET, 2) {
            Ok(view.base + (addr & OFFSET))
        } else {
            Err(self.sys.fetch_trap(pstr::FRE))
        }
    }

    /// Reads an instruction halfword at a checked address.
    pub fn fetch(&mut self, regs: &Regs, target: u32) -> Result<u32, Trap> {
        let attrs = self.attrs(regs, false);
        match self.bus.read(target, Width::Half, Access::Fetch, attrs) {
            Ok(response) => Ok(response.data as u32 & 0xFFFF),
            Err(error) => Err(match error.kind {
                BusErrorKind::Unsupported { .. } => Trap::Bus(error),
                BusErrorKind::DataError => {
                    self.sys.integrity_error(Access::Fetch, target);
                    PIE
                }
                BusErrorKind::Unmapped | BusErrorKind::Denied => self.sys.fetch_trap(pstr::FBE),
            }),
        }
    }
}

/// Words and doublewords need halfword alignment, and word alignment in peripheral space. The
/// latter rests on the author's knowledge of the architecture.
const fn alignment(addr: u32, width: Width) -> u32 {
    match width {
        Width::Byte => 1,
        Width::Word | Width::Double if peripheral(addr) => 4,
        _ => 2,
    }
}

/// The report of an access by MFCR or MTCR that has no defined result here.
fn register_trap(kind: BusErrorKind, offset: u16) -> Trap {
    Trap::Unsupported(match kind {
        BusErrorKind::Unsupported { what } => what,
        _ => {
            let name = csfr::at(offset).map_or_else(String::new, |(d, i)| d.label(i));
            format!("MTCR to {name} while ENDINIT protects it")
        }
    })
}

impl<B: Bus + ?Sized> Env for CoreEnv<'_, B> {
    #[inline]
    fn read(&mut self, regs: &Regs, addr: u32, width: Width) -> Result<u64, Trap> {
        if let Some(target) = self.plain(regs, addr, width)
            && let Some(data) = self.bus.ram_read(target, width)
        {
            return Ok(data);
        }
        self.long_read(regs, addr, width)
    }

    #[inline]
    fn write(&mut self, regs: &Regs, addr: u32, width: Width, data: u64) -> Result<(), Trap> {
        if let Some(target) = self.plain(regs, addr, width)
            && self.bus.ram_write(target, width, data)
        {
            self.code.written(physical(target), width.bytes());
            return Ok(());
        }
        self.long_write(regs, addr, width, data)
    }

    fn read_context_area(&mut self, addr: u32) -> Option<[u8; 64]> {
        let target = self.area(addr)?;
        self.bus.ram_read_area(target)
    }
    fn write_context_area(&mut self, addr: u32, data: &[u8; 64]) -> bool {
        let Some(target) = self.area(addr) else {
            return false;
        };
        let done = self.bus.ram_write_area(target, data);
        if done {
            self.code.area_written(physical(target));
        }
        done
    }

    fn modify(
        &mut self,
        regs: &Regs,
        addr: u32,
        f: &mut dyn FnMut(u32) -> u32,
    ) -> Result<u32, Trap> {
        self.data(regs, addr, 4, Access::Read, 4)?;
        let target = self.data(regs, addr, 4, Access::Write, 4)?;
        let attrs = self.attrs(regs, true);
        let old = self.load(addr, target, Width::Word, attrs)? as u32;
        self.store(addr, target, Width::Word, f(old).into(), attrs)?;
        Ok(old)
    }

    fn read_context(&mut self, addr: u32) -> Result<u32, Trap> {
        let (target, attrs) = self.context(addr)?;
        match self.bus.read(target, Width::Word, Access::Read, attrs) {
            Ok(response) => Ok(response.data as u32),
            Err(error) => Err(self.context_error(addr, error)),
        }
    }

    fn write_context(&mut self, addr: u32, data: u32) -> Result<(), Trap> {
        let (target, attrs) = self.context(addr)?;
        match self.bus.write(target, Width::Word, data.into(), attrs) {
            Ok(_) => {
                self.code.written(physical(target), 4);
                Ok(())
            }
            Err(error) => Err(self.context_error(addr, error)),
        }
    }

    fn read_csfr(&mut self, regs: &Regs, offset: u16) -> Result<u32, Trap> {
        self.sys
            .read(regs, offset)
            .map_err(|kind| register_trap(kind, offset))
    }

    /// An offset without a register has no effect. A read from one gives an undefined value, so
    /// that stays unsupported.
    /// Reference: TC1.6.2 architecture manual volume 2, figure 19 and page 3-274
    fn write_csfr(&mut self, regs: &mut Regs, offset: u16, data: u32) -> Result<(), Trap> {
        if csfr::at(offset).is_none() {
            return Ok(());
        }
        self.sys
            .write(regs, offset, data)
            .map_err(|kind| register_trap(kind, offset))
    }
}
