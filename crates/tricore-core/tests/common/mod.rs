//! A small device around one CPU: scratchpads, flash and a few faulty addresses.
#![allow(dead_code)]
use tricore_base::TrapClass;
use tricore_core::{Core, CoreConfig, Event, Step};
use tricore_memory::{Access, Attrs, Bus, BusError, BusErrorKind, BusResponse, Memory, Width};

/// Program start, in the local view of the PSPR.
pub const CODE: u32 = 0xC000_0000;
pub const BTV: u32 = 0xC000_1000;
pub const BIV: u32 = 0xC000_2000;
pub const DSPR: u32 = 0x7000_0000;
pub const PSPR: u32 = 0x7010_0000;
pub const FLASH: u32 = 0xA000_0000;
/// A peripheral word register.
pub const REGISTER: u32 = 0xF000_1000;
pub const DENIED: u32 = 0xF000_2000;
pub const UNMODELED: u32 = 0xF000_3000;

pub struct Board {
    pub dspr: Memory,
    pub pspr: Memory,
    pub flash: Memory,
    pub register: u64,
    /// Attributes of the last access to the peripheral register.
    pub seen: Option<Attrs>,
    pub fetches: u32,
}

impl Board {
    fn memory(&mut self, addr: u32) -> Option<&mut Memory> {
        [&mut self.dspr, &mut self.pspr, &mut self.flash]
            .into_iter()
            .find(|m| m.contains(addr))
    }
    fn fault(&self, addr: u32) -> BusErrorKind {
        match addr {
            DENIED => BusErrorKind::Denied,
            UNMODELED => BusErrorKind::Unsupported {
                what: "test register".into(),
            },
            _ => BusErrorKind::Unmapped,
        }
    }
}

/// Segment 8 is the cached view of segment A.
fn uncached(addr: u32) -> u32 {
    if addr >> 28 == 8 {
        addr | 1 << 29
    } else {
        addr
    }
}

impl Bus for Board {
    fn read(
        &mut self,
        addr: u32,
        width: Width,
        access: Access,
        attrs: Attrs,
    ) -> Result<BusResponse, BusError> {
        self.fetches += u32::from(access == Access::Fetch);
        if addr == REGISTER {
            self.seen = Some(attrs);
            return Ok(BusResponse {
                data: self.register,
                wait_states: 0,
            });
        }
        let kind = self.fault(addr);
        match self.memory(uncached(addr)) {
            Some(memory) => memory.read(uncached(addr), width, access),
            None => Err(BusError {
                addr,
                access,
                width,
                kind,
            }),
        }
    }
    fn write(
        &mut self,
        addr: u32,
        width: Width,
        data: u64,
        attrs: Attrs,
    ) -> Result<BusResponse, BusError> {
        if addr == REGISTER {
            self.seen = Some(attrs);
            self.register = data;
            return Ok(BusResponse::default());
        }
        let kind = self.fault(addr);
        match self.memory(uncached(addr)) {
            Some(memory) => memory.write(uncached(addr), width, data),
            None => Err(BusError {
                addr,
                access: Access::Write,
                width,
                kind,
            }),
        }
    }
    fn peek(&self, addr: u32, width: Width) -> Option<u64> {
        let addr = uncached(addr);
        [&self.dspr, &self.pspr, &self.flash]
            .into_iter()
            .find_map(|m| m.peek(addr, width))
    }
}

/// Little-endian bytes of instructions. Bit 0 of the opcode gives the length.
pub fn bytes(words: &[u32]) -> Vec<u8> {
    words
        .iter()
        .flat_map(|w| {
            let n = if w & 1 == 0 { 2 } else { 4 };
            w.to_le_bytes().into_iter().take(n)
        })
        .collect()
}

pub struct Rig {
    pub core: Core,
    pub bus: Board,
}

pub const SAVE_AREAS: u32 = 8;
/// The first save area is at DSPR offset 0x8000, in link format: segment 7, offset / 64.
const FIRST_LINK: u32 = 0x7_0000 + 0x8000 / 64;

impl Rig {
    /// A CPU at `CODE` with the program, vector tables and a list of eight save areas.
    pub fn new(program: &[u32]) -> Self {
        let mut bus = Board {
            dspr: Memory::sram(DSPR, 240 * 1024),
            pspr: Memory::sram(PSPR, 64 * 1024),
            flash: Memory::flash(FLASH, 64 * 1024, 32, 16 * 1024),
            register: 0,
            seen: None,
            fetches: 0,
        };
        bus.pspr.load(PSPR, &bytes(program)).unwrap();
        for n in 0..SAVE_AREAS {
            let next = if n + 1 == SAVE_AREAS {
                0
            } else {
                FIRST_LINK + n + 1
            };
            let at = DSPR + 0x8000 + 64 * n;
            bus.dspr.load(at, &next.to_le_bytes()).unwrap();
        }
        let mut core = Core::new(CoreConfig::default());
        core.reset(CODE);
        for (name, value) in [
            ("BTV", BTV),
            ("BIV", BIV),
            ("ISP", 0xD000_7000),
            ("FCX", FIRST_LINK),
            ("LCX", FIRST_LINK + SAVE_AREAS - 2),
            ("sp", 0xD000_6000),
        ] {
            assert!(core.write_register(name, value), "{name}");
        }
        Rig { core, bus }
    }
    pub fn set(mut self, name: &str, value: u32) -> Self {
        assert!(self.core.write_register(name, value), "{name}");
        self
    }
    pub fn get(&self, name: &str) -> u32 {
        self.core.read_register(name).unwrap()
    }
    pub fn place(&mut self, addr: u32, program: &[u32]) {
        self.bus
            .pspr
            .load(addr - CODE + PSPR, &bytes(program))
            .unwrap();
    }
    pub fn step(&mut self) -> Step {
        self.core.step(&mut self.bus)
    }
    /// Steps without an event.
    pub fn quiet(&mut self, steps: usize) {
        for n in 0..steps {
            assert_eq!(self.step().event, None, "step {n}");
        }
    }
    /// Steps until an event.
    pub fn run(&mut self) -> Event {
        for _ in 0..10_000 {
            if let Some(event) = self.step().event {
                return event;
            }
        }
        panic!("no event, pc 0x{:08X}", self.core.regs().pc);
    }
    /// Checks the entry to a trap handler: event, vector, TIN and return address.
    pub fn expect_trap(&mut self, class: TrapClass, tin: u8, return_pc: u32) {
        assert_eq!(self.run(), Event::Trapped { class, tin });
        assert_eq!(self.get("PC"), BTV + 32 * class as u32);
        assert_eq!(self.get("d15"), u32::from(tin));
        assert_eq!(self.get("a11"), return_pc);
    }
}
