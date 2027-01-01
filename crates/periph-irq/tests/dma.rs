//! Replays the sequences of iLLD IfxDma_Dma.c and of the AURIX DMA code examples on a small
//! device: the DMA, the interrupt router and a byte memory.
use periph_irq::{Dma, DmaConfig, MOVE_CYCLES, Router, RouterConfig, SRC_OFFSET};
use sim_kernel::{Rate, SimTime};
use sim_periph::{Clock, Ctx, Effect, IrqLine, Peripheral, Requester, ResetKind, Token};
use std::collections::BTreeMap;
use tricore_memory::{Access, BusError, BusErrorKind, Width};

const SRC: u32 = 0x7000_0000;
const DST: u32 = 0xB000_0000;
const LIST: u32 = 0x7000_1000;
/// Accesses from here on fail.
const HOLE: u32 = 0xD000_0000;
const SPB_HOLE: u32 = 0xF020_0000;
const CYCLE_PS: u64 = 10_000;

// TSR
const RST: u32 = 1;
const HTRE: u32 = 1 << 1;
const TRL: u32 = 1 << 2;
const CH: u32 = 1 << 3;
const ETRL: u32 = 1 << 4;
const HLTREQ: u32 = 1 << 8;
const HLTACK: u32 = 1 << 9;
const ECH: u32 = 1 << 16;
const DCH: u32 = 1 << 17;
const CTL: u32 = 1 << 18;
const HLTCLR: u32 = 1 << 24;
// CHCSR
const ICH: u32 = 1 << 18;
const WRPS: u32 = 1 << 16;
const WRPD: u32 = 1 << 17;
const CWRP: u32 = 1 << 25;
const CICH: u32 = 1 << 26;
const SIT: u32 = 1 << 27;
const SCH: u32 = 1 << 31;
// CHCFGR
const RROAT: u32 = 1 << 19;
const CONTINUOUS: u32 = 1 << 20;
const BITS8: u32 = 0;
const BITS16: u32 = 1 << 21;
const BITS32: u32 = 2 << 21;
const BITS256: u32 = 5 << 21;
const SWAP: u32 = 1 << 27;
const DAISY: u32 = 1 << 28;
// ADICR
const UP: u32 = 1 << 3 | 1 << 7;
/// The default ranges of IfxDma_Dma_initChannelConfig.
const DEFAULT: u32 = UP | 0xFF00;
const SCBE: u32 = 1 << 20;
const DCBE: u32 = 1 << 21;
const STAMP: u32 = 1 << 22;
const WRPSE: u32 = 1 << 24;
const INT_ON_IRDV: u32 = 2 << 26;
const INT_EACH: u32 = 3 << 26;
const fn shct(code: u32) -> u32 {
    code << 16
}
// SRC
const SRR: u32 = 1 << 24;
const IOV: u32 = 1 << 27;

// Python zlib.crc32 over the words of `pattern(4)`, big-endian and little-endian, over their
// source and destination addresses in turn, and over the bytes 22 11 44 33.
const RD_BIG: u32 = 0x998B_B149;
const RD_LITTLE: u32 = 0xCA95_B7A2;
const SD: u32 = 0xDCF6_A7EE;
const RD_HALF: u32 = 0x1D5E_9AF9;

#[derive(Clone, Copy)]
struct Channel {
    source: u32,
    destination: u32,
    shadow: u32,
    adicr: u32,
    chcfgr: u32,
}

impl Default for Channel {
    fn default() -> Self {
        Channel {
            source: SRC,
            destination: DST,
            shadow: 0,
            adicr: DEFAULT,
            chcfgr: BITS32 | RROAT,
        }
    }
}

impl Channel {
    /// The words that IfxDma_Dma_initLinkedListEntry writes, with CHCSR.
    fn entry(self, chcsr: u32) -> [u32; 8] {
        [
            0,
            0,
            self.source,
            self.destination,
            self.adicr,
            self.chcfgr,
            self.shadow,
            chcsr,
        ]
    }
}

struct Bench {
    dma: Dma,
    router: Router,
    memory: BTreeMap<u32, u8>,
    now: SimTime,
    events: BTreeMap<u32, SimTime>,
    /// Address and width of each bus access.
    reads: Vec<(u32, Width)>,
    writes: Vec<(u32, Width)>,
    unsupported: Vec<String>,
}

impl Bench {
    fn new() -> Self {
        let mut b = Bench {
            dma: Dma::new(DmaConfig::TC37X),
            router: Router::new(RouterConfig::TC37X),
            memory: BTreeMap::new(),
            now: SimTime::ZERO,
            events: BTreeMap::new(),
            reads: Vec::new(),
            writes: Vec::new(),
            unsupported: Vec::new(),
        };
        b.clock(Some(100_000_000));
        b
    }
    fn clock(&mut self, hz: Option<u64>) {
        let mut ctx = Ctx::new(self.now);
        self.dma
            .clock_changed(Clock::Spb, hz.and_then(Rate::hz), &mut ctx);
        self.apply(ctx);
    }
    fn apply(&mut self, ctx: Ctx) {
        for effect in ctx.into_effects() {
            let mut next = Ctx::new(self.now);
            match effect {
                Effect::Schedule { at, token } => drop(self.events.insert(token.0, at)),
                Effect::Cancel { token } => drop(self.events.remove(&token.0)),
                Effect::Service { line: IrqLine(n) } => {
                    // SRC_DMACH0 is at 370H and SRC_DMAERR0 at 340H.
                    let index = if n < 128 {
                        0x370 / 4 + n
                    } else {
                        0x340 / 4 + n - 128
                    };
                    self.router.request(index, &mut next);
                }
                Effect::Trigger { source, level } => self.dma.trigger(source, level, &mut next),
                Effect::BusRead { id, addr, width } => {
                    self.reads.push((addr, width));
                    let result = self.access(addr, width, Access::Read).map(|()| {
                        (0..width.bytes()).rev().fold(0, |v, i| {
                            v << 8 | u64::from(*self.memory.get(&(addr + i)).unwrap_or(&0))
                        })
                    });
                    self.dma.bus_complete(id, result, &mut next);
                }
                Effect::BusWrite {
                    id,
                    addr,
                    width,
                    data,
                } => {
                    self.writes.push((addr, width));
                    let result = self.access(addr, width, Access::Write).map(|()| {
                        for i in 0..width.bytes() {
                            self.memory.insert(addr + i, (data >> (8 * i)) as u8);
                        }
                        0
                    });
                    self.dma.bus_complete(id, result, &mut next);
                }
                Effect::Unsupported { what } => self.unsupported.push(what),
                Effect::Pending { .. } => {}
                other => panic!("{other:?}"),
            }
            self.apply(next);
        }
    }
    fn access(&self, addr: u32, width: Width, access: Access) -> Result<(), BusError> {
        let hole = (HOLE..0xE000_0000).contains(&addr) || addr >= SPB_HOLE;
        (!hole).then_some(()).ok_or(BusError {
            addr,
            access,
            width,
            kind: BusErrorKind::Unmapped,
        })
    }
    /// Runs the next event. False when nothing is scheduled.
    fn step(&mut self) -> bool {
        let Some((&token, &at)) = self.events.iter().min_by_key(|(t, at)| (**at, **t)) else {
            return false;
        };
        self.events.remove(&token);
        self.now = at;
        let mut ctx = Ctx::new(at);
        self.dma.event(Token(token), &mut ctx);
        self.apply(ctx);
        true
    }
    fn run(&mut self) {
        for _ in 0..10_000 {
            if !self.step() {
                return;
            }
        }
        panic!("the DMA does not stop");
    }
    fn reg(&mut self, offset: u32) -> u32 {
        let mut ctx = Ctx::new(self.now);
        self.dma.read(offset, Width::Word, &mut ctx).unwrap()
    }
    fn set(&mut self, offset: u32, data: u32) {
        let mut ctx = Ctx::new(self.now);
        self.dma.write(offset, Width::Word, data, &mut ctx).unwrap();
        self.apply(ctx);
    }
    fn tsr(&mut self, c: u32) -> u32 {
        self.reg(0x1E00 + 4 * c)
    }
    fn set_tsr(&mut self, c: u32, bits: u32) {
        self.set(0x1E00 + 4 * c, bits);
    }
    fn word(&mut self, c: u32, index: u32) -> u32 {
        self.reg(0x2000 + 32 * c + 4 * index)
    }
    fn set_word(&mut self, c: u32, index: u32, data: u32) {
        self.set(0x2000 + 32 * c + 4 * index, data);
    }
    fn chcsr(&mut self, c: u32) -> u32 {
        self.word(c, 7)
    }
    fn command(&mut self, c: u32, bits: u32) {
        let v = self.chcsr(c);
        self.set_word(c, 7, v | bits);
    }
    /// IfxDma_Dma_initChannel in its order of writes.
    fn init(&mut self, c: u32, cfg: Channel, hardware: bool) {
        self.set_word(c, 5, cfg.chcfgr);
        self.set_word(c, 4, cfg.adicr);
        let tsr = self.tsr(c);
        self.set_tsr(c, tsr);
        self.set_word(c, 2, cfg.source);
        self.set_word(c, 3, cfg.destination);
        self.set_word(c, 1, 0);
        self.set_word(c, 0, 0);
        if !matches!(cfg.adicr >> 16 & 15, 0..=2) {
            self.set_word(c, 6, cfg.shadow);
        }
        self.set_tsr(c, if hardware { ECH } else { DCH });
    }
    fn start(&mut self, c: u32) {
        self.command(c, SCH);
    }
    fn trigger(&mut self, c: u16) {
        let mut ctx = Ctx::new(self.now);
        self.dma.trigger(c, true, &mut ctx);
        self.apply(ctx);
    }
    fn src_reg(&mut self, index: u32) -> u32 {
        let mut ctx = Ctx::new(self.now);
        self.router
            .read(SRC_OFFSET + 4 * index, Width::Word, &mut ctx)
            .unwrap()
    }
    /// The SRC register of a channel, as IfxDma_getSrcPointer finds it.
    fn channel_src(&mut self, c: u32) -> u32 {
        self.src_reg(0x370 / 4 + c)
    }
    fn error_src(&mut self, partition: u32) -> u32 {
        self.src_reg(0x340 / 4 + partition)
    }
    fn fill(&mut self, addr: u32, words: &[u32]) {
        for (i, w) in words.iter().enumerate() {
            for (j, byte) in w.to_le_bytes().into_iter().enumerate() {
                self.memory.insert(addr + (4 * i + j) as u32, byte);
            }
        }
    }
    fn words(&self, addr: u32, count: u32) -> Vec<u32> {
        (0..count)
            .map(|i| {
                let byte = |j| *self.memory.get(&(addr + 4 * i + j)).unwrap_or(&0);
                u32::from_le_bytes([byte(0), byte(1), byte(2), byte(3)])
            })
            .collect()
    }
}

fn pattern(count: u32) -> Vec<u32> {
    (0..count).map(|i| 0x1000_0001 + i).collect()
}

/// DMA_Mem_to_Mem: a software request moves ten words, and the program polls CHCSR.ICH although
/// the channel interrupt is disabled.
#[test]
fn memory_to_memory_with_polling() {
    let mut b = Bench::new();
    b.fill(SRC, &pattern(10));
    b.init(
        0,
        Channel {
            chcfgr: BITS32 | RROAT | 10,
            ..Channel::default()
        },
        false,
    );
    b.start(0);
    assert_eq!(b.tsr(0), CH);
    assert_eq!(b.chcsr(0), 10);
    assert_eq!(b.chcsr(0) & ICH, 0);
    b.run();
    assert_eq!(b.words(DST, 10), pattern(10));
    assert_eq!(b.tsr(0), 0);
    assert_eq!(b.chcsr(0), ICH);
    assert_eq!((b.word(0, 2), b.word(0, 3)), (SRC + 40, DST + 40));
    assert_eq!(b.channel_src(0) & SRR, 0);
    assert_eq!(b.now.as_ps(), 10 * MOVE_CYCLES * CYCLE_PS);
    b.command(0, CICH);
    assert_eq!(b.chcsr(0), 0);
}

/// iLLD example "Memory-to-Memory Transfers" with 256-bit moves and TSR.CH polling.
#[test]
fn wide_moves_are_bursts_of_double_words() {
    let mut b = Bench::new();
    b.fill(SRC, &pattern(16));
    b.init(
        3,
        Channel {
            chcfgr: BITS256 | RROAT | CONTINUOUS | 2,
            ..Channel::default()
        },
        false,
    );
    b.start(3);
    b.run();
    assert_eq!(b.words(DST, 16), pattern(16));
    assert_eq!(b.tsr(3) & CH, 0);
    let bursts: Vec<_> = (0..8).map(|i| (SRC + 8 * i, Width::Double)).collect();
    assert_eq!(b.reads, bursts);
    assert_eq!(b.word(3, 2), SRC + 64);
}

/// UART_DMA_Transfer: each service request moves one byte from a fixed address.
#[test]
fn a_service_request_moves_a_byte_from_a_fixed_address() {
    let mut b = Bench::new();
    let uart = 0xF000_0648;
    b.init(
        5,
        Channel {
            source: uart,
            adicr: UP | SCBE | INT_ON_IRDV,
            chcfgr: BITS8 | RROAT | CONTINUOUS | 1,
            ..Channel::default()
        },
        true,
    );
    // SRC_ASCLIN0RX at 54H: TOS = DMA, SRPN = 5, enabled.
    let rx = 0x54 / 4;
    let mut ctx = Ctx::new(b.now);
    b.router
        .write(
            SRC_OFFSET + 0x54,
            Width::Word,
            5 | 1 << 11 | 1 << 10,
            &mut ctx,
        )
        .unwrap();
    for (i, byte) in [0x41, 0x42, 0x43].into_iter().enumerate() {
        b.memory.insert(uart, byte);
        let mut ctx = Ctx::new(b.now);
        b.router.request(rx, &mut ctx);
        b.apply(ctx);
        assert_eq!(b.src_reg(rx.into()) & (SRR | IOV), 0);
        assert_eq!(b.tsr(5), HTRE | CH);
        b.run();
        assert_eq!(b.memory.get(&(DST + i as u32)), Some(&byte));
        assert_eq!(b.word(5, 2), uart);
    }
    assert_eq!(b.channel_src(5) & (SRR | IOV), SRR | IOV);
}

/// RROAT = 0 and single mode, as the QSPI driver uses them.
#[test]
fn one_transfer_for_each_request_and_then_disabled() {
    let mut b = Bench::new();
    b.fill(SRC, &[0x0403_0201]);
    b.init(
        1,
        Channel {
            adicr: DEFAULT | INT_ON_IRDV,
            chcfgr: BITS8 | 2,
            ..Channel::default()
        },
        true,
    );
    b.trigger(1);
    b.run();
    assert_eq!(b.tsr(1), HTRE);
    assert_eq!(b.chcsr(1), 1);
    b.trigger(1);
    b.run();
    assert_eq!(b.tsr(1), 0);
    assert_eq!(b.chcsr(1), ICH);
    assert_eq!(b.words(DST, 1), [0x0201]);
    assert_eq!(b.channel_src(1) & (SRR | IOV), SRR);
    b.trigger(1);
    assert_eq!(b.tsr(1), 0);
}

#[test]
fn a_block_moves_several_units_for_one_request() {
    // BLKM codes 0 to 7 (IfxDma_ChannelMove).
    for (code, moves) in [1, 2, 4, 8, 16, 3, 5, 9].into_iter().enumerate() {
        let mut b = Bench::new();
        b.init(
            0,
            Channel {
                chcfgr: BITS16 | (code as u32) << 16 | 3,
                ..Channel::default()
            },
            true,
        );
        b.trigger(0);
        b.run();
        assert_eq!(b.writes.len(), moves);
        assert_eq!(b.chcsr(0) & 0x3FFF, 2);
    }
}

#[test]
fn a_request_during_a_transaction_is_lost() {
    let mut b = Bench::new();
    b.init(
        7,
        Channel {
            chcfgr: BITS32 | RROAT | 2,
            ..Channel::default()
        },
        true,
    );
    b.set(0x1800 + 28, 2);
    b.trigger(7);
    b.trigger(7);
    assert_eq!(b.tsr(7), HTRE | CH | TRL);
    assert_eq!(b.error_src(2) & SRR, 0);
    b.set_tsr(7, CTL | ETRL);
    assert_eq!(b.tsr(7), HTRE | CH | ETRL);
    b.start(7);
    assert_eq!(b.tsr(7), HTRE | CH | ETRL | TRL);
    assert_eq!(b.error_src(2) & SRR, SRR);
    b.run();
    assert_eq!(b.writes.len(), 2);
}

#[test]
fn address_steps_follow_the_factor_and_direction() {
    let mut b = Bench::new();
    b.init(
        0,
        Channel {
            // Source up by 2^2 units, destination down by 2^1 units.
            adicr: 2 | 1 << 3 | 1 << 4,
            chcfgr: BITS16 | RROAT | 3,
            ..Channel::default()
        },
        false,
    );
    b.start(0);
    b.run();
    let at = |v: &[(u32, Width)]| v.iter().map(|a| a.0).collect::<Vec<_>>();
    assert_eq!(at(&b.reads), [SRC, SRC + 8, SRC + 16]);
    assert_eq!(at(&b.writes), [DST, DST - 4, DST - 8]);
}

#[test]
fn a_circular_buffer_wraps_and_reports_it() {
    let mut b = Bench::new();
    b.init(
        0,
        Channel {
            source: SRC + 8,
            // 16 bytes for the source, 4 bytes for the destination.
            adicr: UP | 4 << 8 | 2 << 12 | SCBE | DCBE | WRPSE,
            chcfgr: BITS32 | 3,
            ..Channel::default()
        },
        true,
    );
    b.trigger(0);
    b.run();
    assert_eq!(b.chcsr(0), 2 | WRPD);
    assert_eq!(b.channel_src(0) & SRR, 0);
    b.trigger(0);
    b.run();
    assert_eq!(b.chcsr(0), 1 | WRPD | WRPS);
    assert_eq!(b.channel_src(0) & SRR, SRR);
    assert_eq!((b.word(0, 2), b.word(0, 3)), (SRC, DST));
    b.command(0, CWRP);
    assert_eq!(b.chcsr(0), 1);
}

#[test]
fn interrupt_at_a_count_or_after_each_transfer() {
    for (adicr, last_count) in [(INT_ON_IRDV | 2 << 28, 2), (INT_EACH, 3)] {
        let mut b = Bench::new();
        b.init(
            0,
            Channel {
                adicr: DEFAULT | adicr,
                chcfgr: BITS32 | RROAT | 4,
                ..Channel::default()
            },
            false,
        );
        b.start(0);
        while b.channel_src(0) & SRR == 0 {
            assert!(b.step());
        }
        assert_eq!(b.chcsr(0), ICH | last_count);
        b.run();
        let overflow = b.channel_src(0) & IOV != 0;
        assert_eq!(overflow, adicr == INT_EACH);
    }
}

/// iLLD_TC3XX_ADS_DMA_CRC32 and accumulateCRC of the Safety Lite Kit.
#[test]
fn checksums_of_data_and_addresses() {
    let mut b = Bench::new();
    b.fill(SRC, &pattern(4));
    let cfg = Channel {
        chcfgr: BITS32 | RROAT | 4,
        ..Channel::default()
    };
    b.init(10, cfg, false);
    b.start(10);
    b.run();
    assert_eq!(b.word(10, 0), RD_BIG);
    assert_eq!(b.word(10, 1), SD);
    b.init(
        10,
        Channel {
            chcfgr: cfg.chcfgr | SWAP,
            ..cfg
        },
        false,
    );
    b.start(10);
    b.run();
    assert_eq!(b.word(10, 0), RD_LITTLE);
    b.fill(SRC, &[0x4433_2211]);
    b.init(
        10,
        Channel {
            chcfgr: BITS16 | RROAT | 2,
            ..cfg
        },
        false,
    );
    b.start(10);
    b.run();
    assert_eq!(b.word(10, 0), RD_HALF);
}

/// The Safety Lite Kit appends the time stamp after 16 words and accepts 11 to 19 counts.
#[test]
fn a_time_stamp_follows_the_last_move() {
    let mut b = Bench::new();
    b.init(
        10,
        Channel {
            adicr: DEFAULT | STAMP | INT_ON_IRDV,
            chcfgr: BITS32 | RROAT | 16,
            ..Channel::default()
        },
        false,
    );
    let start = b.reg(0x1210);
    b.start(10);
    b.run();
    let stamp = b.words(DST + 64, 1)[0];
    assert!((11..=19).contains(&(stamp - start)), "{stamp}");
    assert_eq!(b.writes.len(), 17);
    assert_eq!(b.channel_src(10) & SRR, SRR);
}

/// DMA_Linked_List_Mode: four transactions from one request, an interrupt after the last.
#[test]
fn a_linked_list_runs_through_and_rearms() {
    let mut b = Bench::new();
    let item = |i: u32| Channel {
        source: SRC + 64 * i,
        destination: DST + 64 * i,
        shadow: LIST + 32 * ((i + 1) % 4),
        adicr: DEFAULT | shct(12) | if i == 3 { INT_ON_IRDV } else { 0 },
        chcfgr: BITS32 | RROAT | 16,
    };
    b.fill(SRC, &pattern(64));
    for i in 0..4 {
        let entry = item(i).entry(if i == 0 { 0 } else { SCH });
        b.fill(LIST + 32 * i, &entry);
    }
    b.init(0, item(0), false);
    b.start(0);
    b.run();
    assert_eq!(b.words(DST, 64), pattern(64));
    assert_eq!(b.channel_src(0) & (SRR | IOV), SRR);
    assert_eq!(b.tsr(0) & CH, 0);
    assert_eq!((b.word(0, 2), b.word(0, 6)), (SRC, LIST + 32));
    b.writes.clear();
    b.start(0);
    b.run();
    assert_eq!(b.writes.len(), 64);
}

/// The iLLD description signals the end of a list with CHCSR.SIT in a loaded set.
#[test]
fn a_loaded_set_can_raise_the_interrupt() {
    let mut b = Bench::new();
    let cfg = Channel {
        shadow: LIST,
        adicr: DEFAULT | shct(12),
        ..Channel::default()
    };
    b.fill(LIST, &cfg.entry(SIT));
    b.init(0, cfg, false);
    b.start(0);
    b.run();
    assert_eq!(b.channel_src(0) & SRR, SRR);
    assert_eq!(b.writes.len(), 1);
}

#[test]
fn an_accumulated_list_keeps_the_checksums_and_a_safe_list_compares_them() {
    let run = |kind: u32, expected: u32| {
        let mut b = Bench::new();
        b.fill(SRC, &pattern(4));
        let first = Channel {
            shadow: LIST,
            adicr: DEFAULT | shct(kind),
            chcfgr: BITS32 | RROAT | 2,
            ..Channel::default()
        };
        let mut second = Channel {
            source: SRC + 8,
            destination: DST + 8,
            adicr: DEFAULT,
            ..first
        }
        .entry(SCH);
        second[1] = expected;
        b.fill(LIST, &second);
        b.set(0x120, 7 << 16 | 1 << 26);
        b.init(0, first, false);
        b.start(0);
        b.run();
        b
    };
    let mut b = run(13, 0);
    assert_eq!((b.word(0, 0), b.word(0, 1)), (RD_BIG, SD));
    let mut b = run(14, 1);
    assert_eq!(b.writes.len(), 2);
    assert_eq!(b.reg(0x124), 1 << 25);
    assert_eq!(b.error_src(0) & SRR, SRR);
    let first_half = b.word(0, 1);
    let mut b = run(14, first_half);
    assert_eq!(b.writes.len(), 4);
    assert_eq!(b.word(0, 1), SD);
}

#[test]
fn a_shadow_address_waits_for_the_next_transaction() {
    let mut b = Bench::new();
    b.fill(SRC, &pattern(8));
    b.init(
        0,
        Channel {
            adicr: DEFAULT | shct(1),
            chcfgr: BITS32 | RROAT | CONTINUOUS | 2,
            ..Channel::default()
        },
        false,
    );
    b.start(0);
    b.set_word(0, 2, SRC + 16);
    assert_eq!((b.word(0, 2), b.word(0, 6)), (SRC, SRC + 16));
    b.run();
    assert_eq!(b.words(DST, 2), pattern(2));
    b.start(0);
    assert_eq!((b.word(0, 2), b.word(0, 6)), (SRC + 16, 0));
    b.run();
    assert_eq!(b.words(DST + 8, 2), pattern(8)[4..6]);
}

#[test]
fn bus_errors_set_the_flags_of_the_engine() {
    let mut b = Bench::new();
    b.set(0x120, 1 << 16 | 1 << 17);
    b.init(
        9,
        Channel {
            source: HOLE,
            ..Channel::default()
        },
        false,
    );
    b.start(9);
    b.run();
    assert_eq!(b.reg(0x124), 1 << 16 | 1 << 21 | 9);
    assert!(b.writes.is_empty());
    assert_eq!(b.error_src(0) & SRR, SRR);
    assert_eq!(b.tsr(9) & CH, 0);
    // IfxDma_clearErrorFlags with the mask of the Safety Kit.
    b.set(0x128, 0x0733_0000);
    assert_eq!(b.reg(0x124) >> 16, 0);
    b.init(
        9,
        Channel {
            destination: SPB_HOLE,
            ..Channel::default()
        },
        false,
    );
    b.start(9);
    b.run();
    assert_eq!(b.reg(0x124), 1 << 17 | 1 << 20 | 9);
}

#[test]
fn two_engines_take_the_highest_channels_first() {
    let mut b = Bench::new();
    // The requests arrive while the clock is off, so they compete.
    b.clock(None);
    for c in [2, 100, 50] {
        b.init(
            c,
            Channel {
                destination: DST + 4 * c,
                ..Channel::default()
            },
            false,
        );
        b.start(c);
    }
    b.clock(Some(100_000_000));
    b.run();
    let order: Vec<u32> = b.writes.iter().map(|w| (w.0 - DST) / 4).collect();
    assert_eq!(order, [100, 50, 2]);
    assert_eq!(b.now.as_ps(), 2 * MOVE_CYCLES * CYCLE_PS);
}

#[test]
fn a_daisy_chain_continues_with_the_next_lower_channel() {
    let mut b = Bench::new();
    b.init(8, Channel::default(), false);
    b.init(
        7,
        Channel {
            destination: DST + 0x100,
            chcfgr: BITS32 | RROAT | DAISY,
            ..Channel::default()
        },
        true,
    );
    b.trigger(7);
    assert_eq!(b.tsr(7), HTRE);
    b.start(8);
    b.run();
    assert_eq!(b.writes.len(), 2);
    assert_eq!(b.writes.last().unwrap().0, DST + 0x100);
}

/// IfxDma_Dma_deInitChannel, and IfxDma_setChannelHalt with IfxDma_clearChannelHalt.
#[test]
fn halt_and_reset_of_a_channel() {
    let mut b = Bench::new();
    let cfg = Channel {
        chcfgr: BITS32 | RROAT | CONTINUOUS | 4,
        ..Channel::default()
    };
    b.init(0, cfg, true);
    b.trigger(0);
    b.set_tsr(0, HLTREQ);
    assert_eq!(b.tsr(0), HTRE | CH | HLTREQ);
    b.run();
    assert_eq!(b.tsr(0), HTRE | CH | HLTREQ | HLTACK);
    assert_eq!(b.chcsr(0), 3);
    b.set_tsr(0, HLTCLR);
    b.step();
    assert_eq!(b.chcsr(0), 2);
    b.set_tsr(0, RST);
    assert_eq!(b.tsr(0), 0);
    assert_eq!(b.chcsr(0), 0);
    assert!(!b.step());
    assert_eq!(b.writes.len(), 2);
}

#[test]
fn suspend_holds_only_enabled_channels() {
    let mut b = Bench::new();
    b.set(0x1A00, 1);
    let mut ctx = Ctx::new(b.now);
    b.dma.freeze(true, &mut ctx);
    assert_eq!((b.reg(0x1C00), b.reg(0x1C04)), (1, 0));
    b.init(0, Channel::default(), false);
    b.init(1, Channel::default(), false);
    b.start(0);
    b.start(1);
    b.run();
    assert_eq!((b.tsr(0) & CH, b.tsr(1) & CH), (CH, 0));
    let mut ctx = Ctx::new(b.now);
    b.dma.freeze(false, &mut ctx);
    b.apply(ctx);
    b.run();
    assert_eq!(b.tsr(0) & CH, 0);
}

#[test]
fn the_clock_control_register_stops_the_module() {
    let mut b = Bench::new();
    b.init(0, Channel::default(), false);
    b.start(0);
    b.set(0, 1);
    assert_eq!(b.reg(0), 3);
    assert!(!b.step());
    b.set(0, 0);
    b.run();
    assert_eq!(b.writes.len(), 1);
}

#[test]
fn unknown_modes_stop_with_a_diagnostic() {
    for (adicr, chcfgr) in [
        (shct(8), 0),
        (shct(15), 0),
        (shct(3), 0),
        (0, 1 << 24),
        (0, 7 << 21),
    ] {
        let mut b = Bench::new();
        b.init(
            0,
            Channel {
                adicr: DEFAULT | adicr,
                chcfgr,
                ..Channel::default()
            },
            false,
        );
        b.start(0);
        b.run();
        assert_eq!(b.unsupported.len(), 1);
        assert!(b.writes.is_empty());
    }
    let mut b = Bench::new();
    b.trigger(128);
    assert_eq!(b.unsupported.len(), 1);
}

#[test]
fn registers_names_and_protection() {
    let mut b = Bench::new();
    assert_eq!(b.dma.irq_line("CH127"), Some(IrqLine(127)));
    assert_eq!(b.dma.irq_line("ERR3"), Some(IrqLine(131)));
    assert_eq!(b.dma.irq_line("ERR4"), None);
    assert_eq!(Dma::new(DmaConfig::TC33X).irq_line("CH64"), None);
    b.set(0x1320 + 4, 1);
    assert_eq!(b.error_src(1) & SRR, SRR);
    let closed = Requester {
        safety_open: false,
        endinit_open: false,
        ..Requester::OPEN
    };
    let mut ctx = Ctx::with_requester(b.now, closed);
    // HRR0 is SV,SE; SUSENR0 and CLC are SV,E; ERRSR0 is BE.
    for offset in [0x1800, 0x1300, 0x40, 0x1A00, 0, 0x124, 0x1210] {
        let e = b.dma.write(offset, Width::Word, 0, &mut ctx).unwrap_err();
        assert_eq!(e.kind, BusErrorKind::Denied, "{offset:X}");
    }
    // A gap, and a channel that TC33x does not have.
    assert!(b.dma.read(0x134, Width::Word, &mut ctx).is_err());
    assert!(
        Dma::new(DmaConfig::TC33X)
            .read(0x2800, Width::Word, &mut ctx)
            .is_err()
    );
    b.set(0x1800, 3);
    b.set(0x1300 + 12, 1);
    assert_eq!(b.dma.bus_master(0), (3, true));
}

#[test]
fn saved_state_continues_a_transaction() {
    let mut b = Bench::new();
    b.fill(SRC, &pattern(6));
    b.init(
        0,
        Channel {
            chcfgr: BITS32 | RROAT | 6,
            ..Channel::default()
        },
        false,
    );
    b.start(0);
    b.step();
    b.step();
    let state = b.dma.save();
    b.dma = Dma::new(DmaConfig::TC37X);
    b.dma.load(&state).unwrap();
    b.run();
    assert_eq!(b.words(DST, 6), pattern(6));
    assert!(Dma::new(DmaConfig::TC33X).load(&state).is_err());
    let mut ctx = Ctx::new(b.now);
    b.dma.reset(ResetKind::Application, &mut ctx);
    assert_eq!(b.word(0, 2), 0);
}
