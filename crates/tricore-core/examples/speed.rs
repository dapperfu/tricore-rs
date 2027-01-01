//! Measures the interpreter: a loop with loads, stores, arithmetic and a call, in DSPR and PSPR.
//!
//! cargo run --release -p tricore-core --example speed
use std::time::Instant;
use tricore_core::{Core, CoreConfig};
use tricore_memory::{Access, Attrs, Bus, BusError, BusErrorKind, BusResponse, Memory, Width};

const DSPR: u32 = 0x7000_0000;
const PSPR: u32 = 0x7010_0000;
const STEPS: u64 = 100_000_000;

/// The words come from the assembler with -mtc162.
const PROGRAM: [u32; 17] = [
    0x2D00_0091, // movh.a %a2,53248
    0x0182,      // mov %d1,0
    0x2440,      // mov.aa %a4,%a2
    0xF3A0,      // mov.a %a3,15
    0x0482,      // mov %d4,0
    0x4354,      // ld.w %d3,[%a4]
    0x3442,      // add %d4,%d3
    0x14C6,      // xor %d4,%d1
    0x4464,      // st.w [%a4+],%d4
    0x51E7_0437, // extr.u %d5,%d4,3,7
    0x440A_3503, // madd %d4,%d4,%d5,%d3
    0x7FF8_30FD, // loop %a3,c
    0x0005_006D, // call 2a
    0x11C2,      // add %d1,1
    0xFFF0_FF1D, // j 6
    0x603F_D48F, // sha %d6,%d4,-3
    0x9000,      // ret
];

struct Ram {
    dspr: Memory,
    pspr: Memory,
}

impl Bus for Ram {
    fn read(
        &mut self,
        addr: u32,
        width: Width,
        access: Access,
        _: Attrs,
    ) -> Result<BusResponse, BusError> {
        let memory = if addr < PSPR { &self.dspr } else { &self.pspr };
        memory.read(addr, width, access)
    }
    fn write(
        &mut self,
        addr: u32,
        width: Width,
        data: u64,
        _: Attrs,
    ) -> Result<BusResponse, BusError> {
        if addr < PSPR {
            return self.dspr.write(addr, width, data);
        }
        Err(BusError {
            addr,
            access: Access::Write,
            width,
            kind: BusErrorKind::Denied,
        })
    }
    fn peek(&self, _: u32, _: Width) -> Option<u64> {
        None
    }
}

fn main() {
    let mut ram = Ram {
        dspr: Memory::sram(DSPR, 240 * 1024),
        pspr: Memory::sram(PSPR, 64 * 1024),
    };
    let mut at = PSPR;
    for word in PROGRAM {
        let len = if word & 1 == 0 { 2 } else { 4 };
        ram.pspr
            .load(at, &word.to_le_bytes()[..len])
            .expect("the program fits");
        at += len as u32;
    }
    // Two save areas at DSPR offset 0x8000.
    ram.dspr
        .load(DSPR + 0x8000, &0x7_0201u32.to_le_bytes())
        .expect("the save area fits");
    let mut core = Core::new(CoreConfig::default());
    core.reset(0xC000_0000);
    core.regs_mut().fcx = 0x7_0200;

    let bus: &mut dyn Bus = &mut ram;
    let start = Instant::now();
    for _ in 0..STEPS {
        if let Some(event) = core.step(bus).event {
            println!("stopped at 0x{:08X}: {event:?}", core.regs().pc);
            return;
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "{:.1} million instructions per second",
        STEPS as f64 / seconds / 1e6
    );
}
