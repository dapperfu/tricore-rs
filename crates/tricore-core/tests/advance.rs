//! `advance` against `step` with random instructions: same CPU state, same memory.
use tricore_core::{Core, CoreConfig, Event, Paced};
use tricore_memory::{Access, Attrs, Bus, BusError, BusErrorKind, BusResponse, Memory, Width};

const DSPR: u32 = 0x7000_0000;
const PSPR: u32 = 0x7010_0000;
const SIZE: u32 = 0x1_0000;
/// Link of the first free save area, at offset 0x8000 of the DSPR.
const FREE: u32 = 0x7_0000 + 0x8000 / 64;

#[derive(Clone, PartialEq)]
struct Ram {
    memories: [Memory; 2],
    quick: bool,
}

impl Ram {
    fn of(&mut self, addr: u32) -> Option<&mut Memory> {
        self.memories.iter_mut().find(|m| m.contains(addr))
    }
}

impl Bus for Ram {
    fn read(
        &mut self,
        addr: u32,
        width: Width,
        access: Access,
        _: Attrs,
    ) -> Result<BusResponse, BusError> {
        let kind = BusErrorKind::Unmapped;
        let error = BusError {
            addr,
            access,
            width,
            kind,
        };
        self.of(addr).ok_or(error)?.read(addr, width, access)
    }
    fn write(
        &mut self,
        addr: u32,
        width: Width,
        data: u64,
        _: Attrs,
    ) -> Result<BusResponse, BusError> {
        let (access, kind) = (Access::Write, BusErrorKind::Unmapped);
        let error = BusError {
            addr,
            access,
            width,
            kind,
        };
        self.of(addr).ok_or(error)?.write(addr, width, data)
    }
    fn peek(&self, addr: u32, width: Width) -> Option<u64> {
        self.memories
            .iter()
            .find(|m| m.contains(addr))?
            .peek(addr, width)
    }
    fn ram_read(&mut self, addr: u32, width: Width) -> Option<u64> {
        if !self.quick {
            return None;
        }
        self.of(addr)?.quick_read(addr, width)
    }
    fn ram_write(&mut self, addr: u32, width: Width, data: u64) -> bool {
        self.quick
            && self
                .of(addr)
                .is_some_and(|m| m.quick_write(addr, width, data))
    }
    fn ram_read_area(&mut self, addr: u32) -> Option<[u8; 64]> {
        if !self.quick {
            return None;
        }
        self.of(addr)?.read_area(addr)
    }
    fn ram_write_area(&mut self, addr: u32, data: &[u8; 64]) -> bool {
        self.quick && self.of(addr).is_some_and(|m| m.write_area(addr, data))
    }
}
impl Paced for Ram {
    fn at(&mut self, _: u64) {}
    fn disturbed(&self) -> bool {
        false
    }
}

struct Random(u64);
impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }
}

/// Purpose: Find any instruction that the fast loop runs differently from `step`.
/// Rationale: Firmware uses a small part of the instruction set, random words use all of it.
/// Requirements: None
/// Plans: 39@plans/20270101_152202_faster-cpu-execution.md
#[test]
fn equals_step() {
    let mut executed = 0u64;
    for seed in 1..=6000u64 {
        let mut r = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut ram = Ram {
            memories: [Memory::sram(DSPR, SIZE), Memory::sram(PSPR, SIZE)],
            quick: false,
        };
        let mut at = PSPR;
        while at < PSPR + 0x800 {
            let word = loop {
                let w = r.next();
                let Some(insn) = tricore_isa::decode(w) else {
                    continue;
                };
                // CSFR writes and waits mostly end a run, so they stay rare.
                let name = format!("{:?}", insn.op);
                if (name.contains("Mtcr") || name.contains("Wait")) && !r.next().is_multiple_of(16)
                {
                    continue;
                }
                break w;
            };
            ram.memories[1].load(at, &word.to_le_bytes()).unwrap();
            at += u32::from(tricore_isa::length(word));
        }
        let data: Vec<u8> = (0..0x4000).map(|_| r.next() as u8).collect();
        ram.memories[0].load(DSPR, &data).unwrap();
        // A free list of 16 areas.
        for n in 0..16u32 {
            let link = if n == 15 { 0 } else { FREE + n + 1 };
            ram.memories[0]
                .load(DSPR + 0x8000 + 64 * n, &link.to_le_bytes())
                .unwrap();
        }
        let config = CoreConfig {
            dspr_size: SIZE,
            pspr_size: SIZE,
            ..CoreConfig::default()
        };
        let mut slow = Core::new(config);
        slow.reset(PSPR);
        let regs = slow.regs_mut();
        for n in 0..16 {
            regs.d[n] = match r.next() % 4 {
                0 => r.next() % 64,
                1 => 0x8000_0000u32.wrapping_sub(r.next() % 3),
                _ => r.next(),
            };
            let base = if r.next().is_multiple_of(2) {
                DSPR
            } else {
                0xD000_0000
            };
            regs.a[n] = (base + 0x1000 + r.next() % 0x2000) & !(r.next() % 4);
        }
        regs.fcx = FREE;
        regs.lcx = FREE + 13;
        regs.btv = PSPR + 0x400;
        if seed % 5 == 0 {
            slow.write_register("cctrl", 2);
        }
        let mut fast = slow.clone();
        let (mut ram_fast, mut budget) = (ram.clone(), 300u64);
        ram_fast.quick = true;
        while budget > 0 {
            let limit = (1 + u64::from(r.next() % 40)).min(budget);
            let run = fast.advance(&mut ram_fast, limit);
            let mut steps = run.count;
            let mut end = run.end;
            if steps == 0 && end.is_none() {
                end = Some(fast.step(&mut ram_fast));
            }
            assert!(steps <= limit);
            for _ in 0..steps {
                let step = slow.step(&mut ram);
                assert_eq!((step.cycles, step.event), (1, None), "seed {seed}");
            }
            let mut stop = false;
            if let Some(end) = end {
                let step = slow.step(&mut ram);
                assert_eq!(step, end, "seed {seed}");
                stop = matches!(
                    end.event,
                    Some(Event::Unsupported(_) | Event::Waiting | Event::Halted)
                );
                steps += 1;
            }
            executed += steps;
            assert_eq!(slow.regs(), fast.regs(), "seed {seed}");
            assert!(
                slow.save().unwrap() == fast.save().unwrap(),
                "seed {seed}: state"
            );
            if stop {
                break;
            }
            budget = budget.saturating_sub(steps.max(1));
        }
        assert!(ram.memories == ram_fast.memories, "seed {seed}: memory");
    }
    assert!(executed > 50_000);
}
