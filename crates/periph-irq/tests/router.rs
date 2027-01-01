//! Replays the iLLD sequences of IfxSrc.h and checks arbitration against TC37x appendix 16.4.
use periph_irq::{Router, RouterConfig, SRC_OFFSET};
use proptest::prelude::*;
use sim_kernel::SimTime;
use sim_periph::{Ctx, Effect, Peripheral, Requester, ResetKind};
use tricore_memory::{BusErrorKind, MasterId, Width};

// SRC indexes from IfxSrc_reg.h: STM0SR0 is at 300H, GPSR10 at 9B0H.
const STM0_SR0: u16 = 0x300 / 4;
const ASCLIN0_TX: u16 = 0x50 / 4;
const GPSR10: u16 = 0x9B0 / 4;

const CPU0: u32 = 0;
const DMA: u32 = 1;
const CPU1: u32 = 2;
const CPU2: u32 = 3;

const SRR: u32 = 1 << 24;
const CLRR: u32 = 1 << 25;
const SETR: u32 = 1 << 26;
const IOV: u32 = 1 << 27;
const IOVCLR: u32 = 1 << 28;
const SWS: u32 = 1 << 29;
const SWSCLR: u32 = 1 << 30;
const SRE: u32 = 1 << 10;

struct Bench(Router);

impl Bench {
    fn new() -> Self {
        Bench(Router::new(RouterConfig::TC37X))
    }
    fn ctx() -> Ctx {
        Ctx::new(SimTime::ZERO)
    }
    fn src(&mut self, index: u16) -> u32 {
        self.reg(SRC_OFFSET + 4 * u32::from(index))
    }
    fn reg(&mut self, offset: u32) -> u32 {
        self.0.read(offset, Width::Word, &mut Self::ctx()).unwrap()
    }
    fn write(&mut self, offset: u32, data: u32) -> Vec<Effect> {
        let mut ctx = Self::ctx();
        self.0.write(offset, Width::Word, data, &mut ctx).unwrap();
        ctx.into_effects()
    }
    /// A bit field assignment as the compiler emits it: read, modify, write.
    fn modify(&mut self, index: u16, clear: u32, set: u32) -> Vec<Effect> {
        let v = self.src(index);
        self.write(SRC_OFFSET + 4 * u32::from(index), v & !clear | set)
    }
    /// IfxSrc_init and IfxSrc_enable.
    fn init(&mut self, index: u16, tos: u32, priority: u8) {
        self.modify(index, 0xFF, priority.into());
        self.modify(index, 7 << 11, tos << 11);
        self.modify(index, 0, CLRR);
        self.modify(index, 0, SRE);
    }
    fn request(&mut self, index: u16) -> Vec<Effect> {
        let mut ctx = Self::ctx();
        self.0.request(index, &mut ctx);
        ctx.into_effects()
    }
    fn acknowledge(&mut self, cpu: u8, priority: u8) -> (Option<u16>, Vec<Effect>) {
        let mut ctx = Self::ctx();
        let index = self.0.acknowledge(cpu, priority, &mut ctx);
        (index, ctx.into_effects())
    }
}

fn pending(cpu: u8, priority: u8) -> Effect {
    Effect::Pending { cpu, priority }
}

#[test]
fn init_enable_request_and_service() {
    let mut b = Bench::new();
    b.init(STM0_SR0, CPU1, 40);
    assert_eq!(b.src(STM0_SR0), 40 | SRE | CPU1 << 11);
    assert_eq!(b.request(STM0_SR0), [pending(1, 40)]);
    assert_eq!(b.src(STM0_SR0) & SRR, SRR);
    // LWSR2 belongs to CPU1: STAT, ID = C0H and PN = 28H.
    assert_eq!(b.reg(0x220), 0x80C0_0028);
    let (index, effects) = b.acknowledge(1, 40);
    assert_eq!(index, Some(STM0_SR0));
    assert_eq!(effects.last(), Some(&pending(1, 0)));
    assert_eq!(b.src(STM0_SR0) & (SRR | IOV), 0);
    assert_eq!(b.reg(0x220), 0);
    assert_eq!(b.reg(0x224), 0x00C0_0028);
}

#[test]
fn software_request_sets_the_sticky_bit() {
    let mut b = Bench::new();
    b.init(ASCLIN0_TX, CPU0, 5);
    assert_eq!(b.modify(ASCLIN0_TX, 0, SETR), [pending(0, 5)]);
    assert_eq!(b.src(ASCLIN0_TX) & (SRR | SETR | SWS | IOV), SRR | SWS);
    assert_eq!(b.modify(ASCLIN0_TX, 0, CLRR), [pending(0, 0)]);
    assert_eq!(b.src(ASCLIN0_TX) & (SRR | SWS), SWS);
    b.modify(ASCLIN0_TX, 0, SWSCLR);
    assert_eq!(b.src(ASCLIN0_TX), 5 | SRE);
}

#[test]
fn set_and_clear_together_do_nothing() {
    let mut b = Bench::new();
    b.init(ASCLIN0_TX, CPU0, 5);
    assert_eq!(b.modify(ASCLIN0_TX, 0, SETR | CLRR), []);
    assert_eq!(b.src(ASCLIN0_TX), 5 | SRE);
    b.request(ASCLIN0_TX);
    assert_eq!(b.modify(ASCLIN0_TX, 0, SETR | CLRR), []);
    assert_eq!(b.src(ASCLIN0_TX), 5 | SRE | SRR);
}

#[test]
fn a_second_trigger_before_service_is_an_overflow() {
    let mut b = Bench::new();
    b.init(ASCLIN0_TX, CPU0, 5);
    b.request(ASCLIN0_TX);
    assert_eq!(b.request(ASCLIN0_TX), []);
    assert_eq!(b.src(ASCLIN0_TX) & (SRR | IOV), SRR | IOV);
    b.acknowledge(0, 5);
    assert_eq!(b.src(ASCLIN0_TX) & (SRR | IOV), IOV);
    b.modify(ASCLIN0_TX, 0, IOVCLR);
    assert_eq!(b.src(ASCLIN0_TX), 5 | SRE);
}

#[test]
fn a_disabled_node_keeps_its_request_until_it_is_enabled() {
    let mut b = Bench::new();
    b.write(SRC_OFFSET + 4 * u32::from(STM0_SR0), 9);
    assert_eq!(b.request(STM0_SR0), []);
    assert_eq!(b.src(STM0_SR0), 9 | SRR);
    assert_eq!(b.modify(STM0_SR0, 0, SRE), [pending(0, 9)]);
    assert_eq!(b.modify(STM0_SR0, SRE, 0), [pending(0, 0)]);
}

#[test]
fn the_highest_priority_wins_and_the_next_follows() {
    let mut b = Bench::new();
    b.init(10, CPU0, 3);
    b.init(11, CPU0, 200);
    b.init(12, CPU2, 7);
    assert_eq!(b.request(10), [pending(0, 3)]);
    assert_eq!(b.request(11), [pending(0, 200)]);
    assert_eq!(b.request(12), [pending(2, 7)]);
    let (index, effects) = b.acknowledge(0, 200);
    assert_eq!(index, Some(11));
    assert_eq!(effects.last(), Some(&pending(0, 3)));
    assert_eq!(b.acknowledge(0, 3).0, Some(10));
    assert_eq!(b.0.pending(2), 7);
}

#[test]
fn equal_priorities_are_served_one_after_the_other() {
    let mut b = Bench::new();
    for i in [30, 20] {
        b.init(i, CPU0, 8);
        b.request(i);
    }
    assert_eq!(b.acknowledge(0, 8), (Some(20), vec![pending(0, 8)]));
    assert_eq!(b.acknowledge(0, 8).0, Some(30));
    assert_eq!(b.acknowledge(0, 8), (None, vec![pending(0, 0)]));
}

#[test]
fn priority_zero_never_reaches_a_cpu_but_is_dma_channel_0() {
    let mut b = Bench::new();
    b.init(10, CPU0, 0);
    assert_eq!(b.request(10), []);
    b.init(11, DMA, 0);
    let trigger = |source| Effect::Trigger {
        source,
        level: true,
    };
    assert_eq!(b.request(11), [trigger(0)]);
    b.init(12, DMA, 127);
    assert_eq!(b.request(12), [trigger(127)]);
    assert_eq!(b.src(12) & (SRR | IOV), 0);
}

#[test]
fn a_reserved_provider_takes_no_action() {
    let mut b = Bench::new();
    b.init(10, 7, 50);
    assert_eq!(b.request(10), []);
    assert_eq!(b.src(10) & SRR, SRR);
}

#[test]
fn moving_a_pending_node_moves_the_request() {
    let mut b = Bench::new();
    b.init(10, CPU0, 50);
    b.request(10);
    assert_eq!(
        b.modify(10, 7 << 11, CPU1 << 11),
        [pending(0, 0), pending(1, 50)]
    );
}

#[test]
fn broadcast_requests_every_selected_node() {
    let mut b = Bench::new();
    b.init(GPSR10, CPU0, 1);
    b.init(GPSR10 + 7, CPU1, 2);
    assert_eq!(b.write(0x14, 0x81), [pending(0, 1), pending(1, 2)]);
    assert_eq!(b.reg(0x14), 0);
    assert_eq!(b.src(GPSR10 + 1), 0);
}

#[test]
fn byte_writes_reach_only_their_lane() {
    let mut b = Bench::new();
    b.init(10, CPU0, 50);
    let mut ctx = Bench::ctx();
    let at = SRC_OFFSET + 40;
    b.0.write(at + 3, Width::Byte, SETR >> 24, &mut ctx)
        .unwrap();
    assert_eq!(b.src(10), 50 | SRE | SRR | SWS);
    assert_eq!(b.0.read(at + 2, Width::Half, &mut ctx).unwrap(), 0x2100);
    assert!(b.0.read(at + 1, Width::Half, &mut ctx).is_err());
}

#[test]
fn protection_and_gaps() {
    let mut b = Bench::new();
    let user = Requester {
        master: MasterId(0),
        supervisor: false,
        endinit_open: true,
        safety_open: true,
    };
    let closed = Requester {
        safety_open: false,
        ..Requester::OPEN
    };
    let kind = |b: &mut Bench, offset, requester| {
        let mut ctx = Ctx::with_requester(SimTime::ZERO, requester);
        let r = b.0.write(offset, Width::Word, 0, &mut ctx);
        r.map_err(|e| e.kind)
    };
    assert_eq!(kind(&mut b, SRC_OFFSET, user), Err(BusErrorKind::Denied));
    assert_eq!(kind(&mut b, 0xF0, closed), Err(BusErrorKind::Denied));
    assert_eq!(b.reg(0xF0), u32::MAX);
    assert_eq!(kind(&mut b, 0xF0, Requester::OPEN), Ok(()));
    assert_eq!(b.reg(0xF0), 0);
    // LWSR0 is nBE: no effect, no error. TC37x has no SRB3.
    assert_eq!(kind(&mut b, 0x200, Requester::OPEN), Ok(()));
    assert_eq!(
        kind(&mut b, 0x1C, Requester::OPEN),
        Err(BusErrorKind::Denied)
    );
    assert!(matches!(
        kind(&mut b, 0x84, Requester::OPEN),
        Err(BusErrorKind::Unsupported { .. })
    ));
}

#[test]
fn an_application_reset_keeps_the_debug_nodes() {
    let mut b = Bench::new();
    b.init(0, CPU0, 90);
    b.init(ASCLIN0_TX, CPU0, 91);
    b.request(0);
    b.request(ASCLIN0_TX);
    let mut ctx = Bench::ctx();
    b.0.reset(ResetKind::Application, &mut ctx);
    assert_eq!(ctx.effects(), [pending(0, 90)]);
    assert_eq!(b.src(ASCLIN0_TX), 0);
    b.0.reset(ResetKind::PowerOn, &mut ctx);
    assert_eq!(b.src(0), 0);
    assert_eq!(b.0.pending(0), 0);
}

#[test]
fn saved_state_continues() {
    let mut b = Bench::new();
    b.init(10, CPU0, 50);
    b.request(10);
    let mut c = Bench::new();
    c.0.load(&b.0.save()).unwrap();
    assert_eq!(c.acknowledge(0, 50).0, Some(10));
    assert!(Router::new(RouterConfig::TC39X).load(&b.0.save()).is_err());
}

proptest! {
    /// The sorted queues agree with a scan of all nodes, after any sequence of operations.
    #[test]
    fn arbitration_matches_a_full_scan(
        ops in prop::collection::vec((0u16..12, 0u8..5, 0u32..5, 0u8..4), 1..80)
    ) {
        let mut b = Bench::new();
        for (index, priority, tos, op) in ops {
            match op {
                0 => b.init(index, tos, priority),
                1 => drop(b.request(index)),
                2 => drop(b.modify(index, SRE, 0)),
                _ => drop(b.acknowledge(0, priority)),
            }
            for (cpu, tos) in [(0u8, CPU0), (1, CPU1), (2, CPU2)] {
                let scan = (0..12)
                    .map(|i| b.src(i))
                    .filter(|v| v & (SRE | SRR) == SRE | SRR && v >> 11 & 7 == tos)
                    .map(|v| v as u8)
                    .max()
                    .unwrap_or(0);
                prop_assert_eq!(b.0.pending(cpu), scan);
            }
        }
    }
}
