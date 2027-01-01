//! Random traffic and register use.
mod support;
use periph_can::{CanFormat, CanFrame, Participant, ParticipantConfig};
use sim_kernel::Rate;
use sim_nets::Logic;
use sim_periph::{Clock, Peripheral, ResetKind};
use support::*;

/// xorshift64*
struct Random(u64);

impl Random {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32 % n
    }
}

/// Nodes 0 and 1 and a partner on a wire, nodes 2 and 3 on the bus inside the module.
fn network(fd: bool) -> Rig {
    let mut rig = Rig::new();
    let config = ParticipantConfig {
        clock_hz: 80_000_000,
        bit_rate: 500_000,
        data_rate: Some(1_000_000),
        sample_percent: 80,
        silent: false,
    };
    for node in 0..4 {
        rig.init_node(node, fd);
        let counters = [(TSCC, 1 | (node as u32) << 16), (TOCC, 2000 << 16 | 1)];
        rig.configure(node, &counters);
        rig.set(node, IE, 0x3FFF_FFFF);
        if node >= 2 {
            rig.loop_back(node);
        }
    }
    let partner = Participant::new(rig.now, config).expect("bit rate");
    rig.connect(&[0, 1], vec![partner]);
    rig
}

fn act(rig: &mut Rig, r: &mut Random) {
    let node = r.below(4) as usize;
    let data = [r.below(u32::MAX), r.below(u32::MAX)];
    match r.below(100) {
        0..=39 => {
            let buffer = r.below(2);
            if rig.get(node, TXBRP) >> buffer & 1 == 0 {
                rig.send(node, buffer, r.below(0x800), data);
            }
        }
        40..=54 => {
            let bytes = data[0].to_le_bytes();
            let bytes = &bytes[..r.below(5) as usize];
            let format = match r.below(2) {
                0 => CanFormat::Classic,
                _ => CanFormat::Fd {
                    iso: true,
                    brs: r.below(2) != 0,
                    esi: false,
                },
            };
            let frame = CanFrame::new(r.below(0x800), false, format, bytes);
            rig.others[0].send(rig.now, frame.expect("frame"));
        }
        55..=64 => while rig.take_fifo0(node).is_some() {},
        65..=74 => rig.set(node, IR, u32::MAX),
        75..=82 => {
            for register in [PSR, ECR, TSCV, TOCV] {
                rig.get(node, register);
            }
        }
        83 | 84 => rig.set(node, TXBCR, 3),
        85 | 86 => rig.set(node, TOCV, 0),
        // A short to ground, for less or more than an error frame.
        87..=89 => {
            let name = ["RXD00A", "RXD01A"][node & 1];
            rig.pin(name, Logic::Low);
            rig.run(u64::from(r.below(20)) * BIT / 2);
            rig.pin(name, Logic::High);
        }
        90..=95 => {
            // Software starts a node again, also after bus-off.
            rig.open(node);
            rig.close(node);
        }
        96 => {
            let hz = CAN_HZ / (1 + u64::from(r.below(2)));
            rig.act(|can, ctx| can.clock_changed(Clock::Can, Rate::hz(hz), ctx));
            rig.run_bits(20);
            rig.act(|can, ctx| can.clock_changed(Clock::Can, Rate::hz(CAN_HZ), ctx));
        }
        97 => {
            let saved = rig.can.save();
            rig.can.load(&saved).expect("own state");
        }
        _ => {}
    }
}

/// Purpose: Reach the checks that debug builds make after each update: a node that was not marked
/// as changed has the same pin and timers after a full computation.
/// Rationale: A forgotten mark shows only in some order of events, which fixed tests may miss.
/// Requirements: None
/// Plans: 34@plans/20270101_155719_faster-can.md
#[test]
fn every_change_of_a_node_is_seen() {
    let (mut events, mut frames, mut services) = (0, 0, 0);
    for seed in 1..=12 {
        let mut r = Random(seed);
        let mut rig = network(seed % 2 == 0);
        for _ in 0..300 {
            rig.run(u64::from(r.below(150)) * BIT + u64::from(r.below(1_000_000)));
            act(&mut rig, &mut r);
        }
        events += rig.events;
        frames += rig.others[0].take_log().len();
        services += rig.services.len();
        rig.act(|can, ctx| can.reset(ResetKind::Module, ctx));
        assert!(rig.queue.is_empty(), "no timer after a reset");
        assert_eq!(rig.unsupported, Vec::<String>::new());
    }
    assert!(
        events > 50_000 && frames > 500 && services > 500,
        "{events} {frames} {services}"
    );
}
