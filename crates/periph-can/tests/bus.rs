//! Several nodes on one wire, with the faults of a real bus.

mod support;
use periph_can::{
    CanError, CanFormat, CanFrame, Participant, ParticipantConfig, ParticipantEvent, Transceiver,
};
use sim_kernel::SimTime;
use sim_nets::Logic;
use support::*;

const CONFIG: ParticipantConfig = ParticipantConfig {
    clock_hz: 80_000_000,
    bit_rate: 500_000,
    data_rate: Some(1_000_000),
    sample_percent: 80,
    silent: false,
};

fn partner(now: SimTime) -> Participant {
    Participant::new(now, CONFIG).expect("bit rate")
}
fn classic(id: u32, data: &[u8]) -> CanFrame {
    CanFrame::new(id, false, CanFormat::Classic, data).expect("frame")
}

/// Node 0 of the module and one participant.
fn pair(fd: bool) -> Rig {
    let mut rig = Rig::new();
    rig.init_node(0, fd);
    rig.connect(&[0], vec![partner(SimTime::from_ps(0))]);
    rig.run_bits(12);
    rig
}
fn log(rig: &mut Rig) -> Vec<ParticipantEvent> {
    rig.others[0].take_log().into_iter().map(|e| e.1).collect()
}

#[test]
fn a_frame_appears_bit_by_bit_on_the_pin() {
    let mut rig = pair(false);
    rig.edges.clear();
    rig.send(0, 0, 0x777, [0xC0CA_C01A, 0xBA5E_BA11]);
    rig.run_bits(150);
    let start = rig.edges[0].0;
    // The level in the middle of each bit, from the edges on TXD00.
    let level = |bit: u64| {
        let t = start.after(bit * BIT + BIT / 2).expect("time");
        rig.edges.iter().rev().find(|e| e.0 <= t).expect("edge").2
    };
    // The bit string of `encoding_matches_an_independent_computation`.
    let expected = 0x5D_DC41_6B05_9582_11BA_5EBA_0890_u128;
    for i in 0..102 {
        assert_eq!(level(i), expected >> (101 - i) & 1 != 0, "bit {i}");
    }
    assert!((102..130).all(level), "recessive after the CRC");
    assert_eq!(
        log(&mut rig),
        [ParticipantEvent::Received(classic(
            0x777,
            &[0x1A, 0xC0, 0xCA, 0xC0, 0x11, 0xBA, 0x5E, 0xBA]
        ))]
    );
    assert_eq!(rig.get(0, TXBTO), 1);
    // No errors: LEC 0, DLEC unchanged, idle.
    assert_eq!(rig.get(0, PSR), 0x708);
}

#[test]
fn the_module_receives_and_acknowledges() {
    let mut rig = pair(false);
    let frame = classic(0x2A5, &[1, 2, 3]);
    rig.edges.clear();
    rig.others[0].send(rig.now, frame);
    rig.run_bits(100);
    assert_eq!(log(&mut rig), [ParticipantEvent::Sent(frame)]);
    // The module drives the ACK slot only: one bit.
    let [(t0, 0, false), (t1, 0, true)] = rig.edges[..] else {
        panic!("{:?}", rig.edges);
    };
    assert_eq!(t1.since(t0), Some(BIT));
    assert_eq!(rig.read(ram(0) + FIFO0 + 8), 0x0003_0201);
    assert_eq!(rig.take_fifo0(0), Some(0x2A5));
}

#[test]
fn the_lower_identifier_wins_and_the_loser_repeats() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.init_node(1, false);
    rig.connect(&[0, 1], vec![partner(SimTime::from_ps(0))]);
    // Requested while the nodes still wait for an idle bus, so both begin in the same bit.
    rig.send(0, 0, 0x555, [0; 2]);
    rig.send(1, 0, 0x554, [0; 2]);
    rig.run_bits(400);
    let ids: Vec<_> = log(&mut rig)
        .into_iter()
        .map(|e| match e {
            ParticipantEvent::Received(f) => f.id,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(ids, [0x554, 0x555]);
    assert_eq!(rig.take_fifo0(0), Some(0x554));
    assert_eq!(rig.take_fifo0(1), Some(0x555));
    for node in [0, 1] {
        assert_eq!(rig.get(node, ECR), 0, "losing is no error");
        assert_eq!(rig.get(node, TXBTO), 1);
    }
}

/// A node alone on the bus: 16 missing acknowledgements make it error-passive, and no more than
/// that, because an error-passive transmitter does not count them.
#[test]
fn without_acknowledge_the_node_stays_error_passive() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.connect(&[0], vec![]);
    rig.set(0, IE, 3 << 23);
    rig.set(0, GRINT1, 9 << 12);
    rig.send(0, 0, 0x123, [0; 2]);
    rig.run_bits(4000);
    assert_eq!(rig.get(0, ECR) & 0xFFFF, 128);
    // LEC is ACK. EP and EW, not BO.
    assert_eq!(rig.get(0, PSR) & 0xE7, 0x63);
    assert_eq!(rig.get(0, TXBRP), 1, "still pending");
    assert_eq!(rig.lines(), [9, 9], "warning, then passive");

    // A partner arrives: the next repetition succeeds.
    let now = rig.now;
    rig.others.push(partner(now));
    rig.bus = Some(periph_can::CanWire::new(&[Transceiver::default(); 2]));
    rig.run_bits(400);
    assert_eq!(rig.get(0, TXBRP), 0);
    assert_eq!(rig.get(0, ECR) & 0xFF, 127);
}

#[test]
fn a_node_without_retransmission_gives_up() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.open(0);
    rig.modify(0, CCCR, 0, 1 << 6);
    rig.close(0);
    rig.connect(&[0], vec![]);
    rig.send(0, 0, 0x123, [0; 2]);
    rig.run_bits(1000);
    assert_eq!(rig.get(0, ECR), 8 | 1 << 16);
    assert_eq!((rig.get(0, TXBRP), rig.get(0, TXBCF)), (0, 1));
    assert_eq!(rig.get(0, TXBTO), 0);
}

/// A short to the dominant level: the node reads dominant bits where it sends recessive ones.
#[test]
fn a_shorted_bus_leads_to_bus_off_and_recovery() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.connect(&[0], vec![]);
    rig.set(0, IE, 1 << 25);
    rig.set(0, GRINT1, 4 << 24);
    rig.run_bits(12);
    rig.send(0, 0, 0x7FF, [!0; 2]);
    // In the data field. During arbitration the node would lose and become a receiver.
    rig.run_bits(35);
    let now = rig.now;
    rig.bus.as_mut().expect("bus").force(now, Some(false));
    rig.run_bits(1000);
    assert_eq!(rig.lines(), [4]);
    assert_eq!(rig.get(0, PSR) >> 7 & 1, 1);
    assert_eq!(rig.get(0, CCCR) & 1, 1, "bus-off sets INIT");
    assert!(rig.txd[0], "pin released");

    let now = rig.now;
    rig.bus.as_mut().expect("bus").force(now, None);
    rig.run_bits(1);
    rig.others.push(partner(now));
    rig.bus = Some(periph_can::CanWire::new(&[Transceiver::default(); 2]));
    rig.run_bits(2000);
    assert_eq!(rig.get(0, PSR) >> 7 & 1, 1, "waits for software");
    rig.modify(0, CCCR, 1, 0);
    // 129 sequences of 11 bits are 1419 bits.
    rig.run_bits(600);
    assert_eq!(rig.get(0, ECR) >> 8 & 0x7F, 600 / 11);
    assert_eq!(rig.get(0, PSR) & 7, 5, "Bit0 error for each sequence");
    rig.run_bits(1419 - 602);
    assert_eq!(rig.get(0, PSR) >> 7 & 1, 1);
    rig.run_bits(4);
    assert_eq!(rig.get(0, PSR) >> 5 & 7, 0);
    assert_eq!(rig.get(0, ECR) & 0xFFFF, 0);
    // The request survived and goes out now.
    rig.run_bits(200);
    assert_eq!(rig.get(0, TXBTO), 1);
}

/// RXD00A open: the node does not see its own dominant SOF.
#[test]
fn a_cut_receive_wire_gives_bit0_errors() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.pin("RXD00A", Logic::HighZ);
    rig.send(0, 0, 0x123, [0; 2]);
    rig.run_bits(40);
    assert_eq!(rig.get(0, PSR) & 7, 5);
    rig.run_bits(3000);
    assert_eq!(rig.get(0, PSR) >> 7 & 1, 1, "bus-off");
}

#[test]
fn the_selected_input_receives() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.open(0);
    rig.set(0, NPCR, 1);
    rig.close(0);
    rig.run_bits(12);
    rig.pin("RXD00A", Logic::Low);
    rig.run_bits(3);
    assert_eq!(rig.get(0, PSR) >> 3 & 3, 1, "input A is not selected");
    rig.pin("RXD00B", Logic::Low);
    rig.run_bits(3);
    assert_eq!(rig.get(0, PSR) >> 3 & 3, 2, "receiver");
    assert_eq!(rig.get(0, TEST) >> 7 & 1, 0);
}

/// A CAN FD frame of 64 bytes at 500 kbit/s and 1 Mbit/s, in both directions.
#[test]
fn bit_rate_switch_over_the_pins() {
    let data: Vec<u8> = (0..64).collect();
    let format = |esi| CanFormat::Fd {
        iso: true,
        brs: true,
        esi,
    };
    let frame = CanFrame::new(0x444, false, format(false), &data).expect("frame");
    let mut rig = pair(true);
    rig.configure(0, &[(TXESC, 7), (RXESC, 7)]);
    rig.run_bits(12);
    let tx = ram(0) + TX_BUFFERS;
    rig.write(tx, 0x444 << 18);
    rig.write(tx + 4, 3 << 20 | 15 << 16);
    for (i, chunk) in (0u32..).zip(data.chunks(4)) {
        let word = u32::from_le_bytes(chunk.try_into().expect("word"));
        rig.write(tx + 8 + 4 * i, word);
    }
    rig.edges.clear();
    rig.set(0, TXBAR, 1);
    rig.run_bits(500);
    assert_eq!(log(&mut rig), [ParticipantEvent::Received(frame)]);
    // After a switch DLEC reports success, and LEC keeps its value.
    assert_eq!(rig.get(0, PSR) & 0x707, 0x007);
    // The data phase has edges one fast bit apart.
    let shortest = rig.edges.windows(2).filter_map(|e| e[1].0.since(e[0].0));
    assert_eq!(shortest.min(), Some(BIT / 2));

    rig.others[0].send(rig.now, frame);
    rig.run_bits(500);
    assert_eq!(log(&mut rig), [ParticipantEvent::Sent(frame)]);
    assert_eq!(rig.read(ram(0) + FIFO0 + 4), 1 << 31 | 3 << 20 | 15 << 16);
    assert_eq!(rig.read(ram(0) + FIFO0 + 8 + 60), 0x3F3E_3D3C);
    // RFDF and RBRS.
    assert_eq!(rig.get(0, PSR) >> 11 & 15, 0b0110);
}

/// A loop delay longer than a data bit needs delay compensation.
#[test]
fn delay_compensation_measures_the_loop() {
    for compensated in [false, true] {
        let mut rig = Rig::new();
        rig.init_node(0, true);
        let dbtp = 1 << 16 | 7 << 8 | 1 << 4 | 1; // 2 cycles, 11 quanta: 275 ns
        rig.configure(
            0,
            &[(DBTP, dbtp | u32::from(compensated) << 23), (TDCR, 18 << 8)],
        );
        let slow = Transceiver {
            tx_delay_ps: 200_000,
            rx_delay_ps: 100_000,
            ..Default::default()
        };
        // The other module node listens at the same rate.
        rig.init_node(1, true);
        rig.configure(1, &[(DBTP, dbtp)]);
        rig.connect_with(&[0, 1], vec![], &[slow, Transceiver::default()]);
        rig.run_bits(12);
        let tx = ram(0) + TX_BUFFERS;
        rig.write(tx, 0x555 << 18);
        rig.write(tx + 4, 3 << 20 | 8 << 16);
        rig.write(tx + 8, 0x5555_AAAA);
        rig.write(tx + 12, 0x1234_5678);
        rig.set(0, TXBAR, 1);
        rig.run_bits(120);
        assert_eq!(rig.get(0, TXBTO) == 1, compensated);
        if compensated {
            // 300 ns are 24 cycles of 12.5 ns, and the offset is 18.
            assert_eq!(rig.get(0, PSR) >> 16, 24 + 18);
            assert_eq!(rig.take_fifo0(1), Some(0x555));
        } else {
            assert_ne!(rig.get(0, IR) & 1 << 28, 0, "error in the data phase");
        }
    }
}

/// Clocks that differ by one percent still agree through resynchronization.
#[test]
fn resynchronization_follows_a_slow_partner() {
    for clock_hz in [79_200_000u32, 80_800_000] {
        let config = ParticipantConfig {
            clock_hz,
            bit_rate: clock_hz / 160,
            data_rate: None,
            ..CONFIG
        };
        let other = Participant::new(SimTime::from_ps(0), config).expect("bit rate");
        let mut rig = Rig::new();
        rig.init_node(0, false);
        rig.connect(&[0], vec![other]);
        rig.run_bits(12);
        let frame = classic(0x155, &[0x5A, 0, 0xFF, 0x80, 1, 0x7E, 0, 0xFF]);
        rig.others[0].send(rig.now, frame);
        rig.run_bits(150);
        assert_eq!(log(&mut rig), [ParticipantEvent::Sent(frame)]);
        rig.send(0, 0, 0x2AA, [0xFF00_FF00, 0x00FF_5A5A]);
        rig.run_bits(150);
        assert!(matches!(log(&mut rig)[..], [ParticipantEvent::Received(_)]));
        assert_eq!(rig.get(0, ECR), 0);
    }
}

/// One disturbed bit destroys the frame for all nodes. The sender repeats it.
#[test]
fn a_disturbance_is_answered_with_an_error_frame() {
    let mut rig = pair(false);
    rig.send(0, 0, 0x555, [0x5555_5555; 2]);
    rig.run_bits(40);
    // The data alternates, so a level of two bits falsifies exactly one of them.
    for level in [Some(false), None] {
        let now = rig.now;
        rig.bus.as_mut().expect("bus").force(now, level);
        rig.run_bits(2);
    }
    rig.run_bits(300);
    let log = log(&mut rig);
    assert!(
        matches!(
            log[..],
            [
                ParticipantEvent::Error(CanError::Stuff),
                ParticipantEvent::Received(_)
            ]
        ),
        "{log:?}"
    );
    // Eight for the error, and one less for the success.
    assert_eq!(rig.get(0, ECR), 7 | 1 << 16);
}

#[test]
fn monitoring_receives_without_a_trace_on_the_bus() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.open(0);
    rig.modify(0, CCCR, 0, 1 << 5);
    rig.close(0);
    rig.init_node(1, false);
    rig.connect(&[0, 1], vec![partner(SimTime::from_ps(0))]);
    rig.edges.clear();
    rig.others[0].send(rig.now, classic(0x40, &[7]));
    rig.run_bits(100);
    assert_eq!(rig.take_fifo0(0), Some(0x40));
    assert!(rig.edges.iter().all(|e| e.1 == 1), "only node 1 answers");
    rig.send(0, 0, 1, [0; 2]);
    assert_eq!(rig.get(0, TXBRP), 0, "requests are held in reset");
}

#[test]
fn internal_loopback_of_one_node_needs_no_partner() {
    for external in [false, true] {
        let mut rig = Rig::new();
        rig.init_node(0, false);
        rig.open(0);
        rig.modify(0, CCCR, 0, 1 << 7 | if external { 0 } else { 1 << 5 });
        rig.set(0, TEST, 1 << 4);
        rig.close(0);
        rig.edges.clear();
        rig.send(0, 0, 0x321, [0; 2]);
        rig.run_bits(150);
        assert_eq!(rig.take_fifo0(0), Some(0x321));
        assert_eq!(rig.get(0, TXBTO), 1);
        assert_eq!(rig.edges.is_empty(), !external);
    }
}

/// A transceiver in standby neither sends nor receives, and takes part again afterwards.
#[test]
fn a_transceiver_in_standby_cuts_the_node_off() {
    let mut rig = pair(false);
    let now = rig.now;
    rig.bus.as_mut().expect("bus").set_standby(now, 1, true);
    rig.send(0, 0, 0x10, [0; 2]);
    rig.run_bits(300);
    assert_eq!(rig.get(0, PSR) & 7, 3, "no acknowledge");
    assert_eq!(log(&mut rig), []);
    let now = rig.now;
    rig.bus.as_mut().expect("bus").set_standby(now, 1, false);
    rig.run_bits(600);
    assert_eq!(rig.get(0, TXBTO), 1);
}
