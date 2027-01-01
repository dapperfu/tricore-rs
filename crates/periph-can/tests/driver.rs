//! The register sequences of iLLD and its examples.

mod support;
use periph_can::fd_len;
use support::*;

/// MCMCAN_1_KIT_TC375_LK: node 0 sends to buffer 0 of node 1 over the internal bus. Both sides
/// report with an interrupt.
#[test]
fn internal_loopback_example() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.set(0, GRINT2, 0 << 28);
    rig.set(0, IE, 1 << 9);
    rig.loop_back(0);

    rig.init_node(1, false);
    // Filter 0 stores identifier 0x777 in receive buffer 0.
    rig.write(ram(1) + STD_FILTERS, 7 << 27 | 0x777 << 16);
    rig.set(1, GRINT2, 1);
    rig.set(1, IE, 1 << 19);
    rig.loop_back(1);

    rig.send(0, 0, 0x777, [0xC0CA_C01A, 0xBA5E_BA11]);
    rig.wait(200, |rig| rig.services.len() == 2);

    // The receiver accepts one bit before the transmitter.
    assert_eq!(rig.lines(), [1, 0]);
    assert_eq!(rig.get(0, IR), 1 << 9);
    assert_eq!(rig.get(1, IR), 1 << 19);
    rig.set(0, IR, 1 << 9);
    rig.set(1, IR, 1 << 19);
    assert_eq!((rig.get(0, IR), rig.get(1, IR)), (0, 0));

    assert_eq!(rig.get(0, TXBTO), 1);
    assert_eq!(rig.get(1, NDAT1), 1);
    let buffer = ram(1) + RX_BUFFERS;
    assert_eq!(rig.read(buffer), 0x777 << 18);
    assert_eq!(rig.read(buffer + 4), 8 << 16);
    assert_eq!(rig.read(buffer + 8), 0xC0CA_C01A);
    assert_eq!(rig.read(buffer + 12), 0xBA5E_BA11);
    rig.set(1, NDAT1, 1);
    assert_eq!(rig.get(1, NDAT1), 0);

    // Nothing of this reached the pins.
    assert!(rig.edges.iter().all(|e| e.2));
}

/// MCMCAN_FD_1_KIT_TC375_LK: four frames from classic to 64 bytes with bit rate switch.
#[test]
fn can_fd_example() {
    let mut rig = Rig::new();
    rig.init_node(0, true);
    rig.configure(0, &[(TXESC, 7)]);
    rig.loop_back(0);
    rig.init_node(1, true);
    rig.configure(1, &[(RXESC, 7)]);
    rig.set(1, GRINT2, 1 << 16);
    rig.set(1, IE, 1);
    rig.loop_back(1);

    // Identifier word, and FDF, BRS and DLC.
    let cases = [
        (0x444 << 18, 8 << 16),
        (1 << 30 | 0x123_4567, 8 << 16),
        (0x777 << 18, 1 << 21 | 13 << 16),
        (1 << 30 | 0xAAB_BCCD, 3 << 20 | 15 << 16),
    ];
    for (case, (t0, t1)) in (0u32..).zip(cases) {
        let tx = ram(0) + TX_BUFFERS;
        let len = fd_len((t1 >> 16 & 15) as u8) as u32;
        let word = |i: u32| (0..4).fold(0, |w, b| w | (case << 6 | (4 * i + b)) << (8 * b));
        rig.write(tx, t0);
        rig.write(tx + 4, t1);
        for i in 0..len / 4 {
            rig.write(tx + 8 + 4 * i, word(i));
        }
        rig.set(0, TXBAR, 1);
        rig.wait(800, |rig| !rig.services.is_empty());
        assert_eq!(rig.lines(), [1]);
        rig.set(1, IR, 1);

        assert_eq!(rig.get(1, RXF0S) >> 8 & 0x3F, case, "get index");
        let rx = ram(1) + FIFO0 + 72 * case;
        assert_eq!(rig.read(rx), t0);
        // ANMF: no filter element matched.
        assert_eq!(rig.read(rx + 4), 1 << 31 | t1);
        for i in 0..len / 4 {
            assert_eq!(rig.read(rx + 8 + 4 * i), word(i));
        }
        rig.set(1, RXF0A, case);
        rig.run_bits(20);
    }
    assert_eq!(rig.get(1, RXF0S) & 0x7F, 0);
}

/// MCMCAN_Filtering_1_KIT_TC375_LK, with the outcomes of its description.
#[test]
fn filtering_example() {
    #[derive(Debug, PartialEq)]
    enum Goes {
        Fifo0,
        Fifo1,
        Buffer(u32),
        Nowhere,
    }
    use Goes::*;
    let std = |kind: u32, action: u32, id1: u32, id2: u32| {
        vec![kind << 30 | action << 27 | id1 << 16 | id2]
    };
    let ext =
        |kind: u32, action: u32, id1: u32, id2: u32| vec![action << 29 | id1, kind << 30 | id2];
    let standard = [
        std(0, 3, 0x17, 0x19),
        std(0, 1, 0x14, 0x1A),
        std(1, 2, 0x184, 0x187),
        std(1, 1, 0x189, 0x189),
        std(2, 1, 0x200, 0x39F),
        std(2, 3, 0x201, 0x39F),
        std(0, 7, 0x325, 2),
        std(0, 7, 0x326, 5),
    ];
    let extended = [
        ext(0, 7, 0x1222_2222, 0),
        ext(0, 2, 0x1999_9999, 0x1BBB_BBBB),
        ext(1, 1, 0x1FFA_BCDE, 0x1FFA_BCDE),
        ext(3, 2, 0x1666_6666, 0x1666_6666),
    ];
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.loop_back(0);
    rig.init_node(1, false);
    for (base, list) in [(STD_FILTERS, &standard[..]), (EXT_FILTERS, &extended[..])] {
        for (i, word) in (0u32..).zip(list.iter().flatten()) {
            rig.write(ram(1) + base + 4 * i, *word);
        }
    }
    rig.configure(
        1,
        &[
            (SIDFC, (8 << 16) | (ram(1) + STD_FILTERS)),
            (XIDFC, (4 << 16) | (ram(1) + EXT_FILTERS)),
            // Standard frames without a match go to FIFO 1, extended ones are rejected.
            (GFC, 1 << 4 | 2 << 2),
        ],
    );
    rig.loop_back(1);

    let cases = [
        (0x13, false, Fifo1),
        (0x14, false, Fifo0),
        (0x17, false, Nowhere),
        (0x19, false, Nowhere),
        (0x1A, false, Fifo0),
        (0x184, false, Fifo1),
        (0x187, false, Fifo1),
        (0x189, false, Fifo0),
        (0x200, false, Fifo0),
        (0x260, false, Fifo0),
        (0x261, false, Nowhere),
        (0x325, false, Buffer(2)),
        (0x326, false, Buffer(5)),
        (0x327, false, Fifo1),
        (0x1222_2222, true, Buffer(0)),
        (0x1999_9998, true, Nowhere),
        (0x1A00_0000, true, Fifo1),
        (0x1FFA_BCDE, true, Fifo0),
        (0x1666_6666, true, Fifo1),
        (0x1666_6667, true, Nowhere),
    ];
    for (id, extended, expected) in cases {
        let t0 = if extended { 1 << 30 | id } else { id << 18 };
        let tx = Rig::tx_buffer(0, 0);
        rig.write(tx, t0);
        rig.write(tx + 4, 0);
        rig.set(0, TXBAR, 1);
        rig.run_bits(150);
        assert_eq!(rig.get(0, TXBTO), 1, "{id:X} acknowledged");

        let found = match (
            rig.get(1, RXF0S) & 0x7F,
            rig.get(1, RXF1S) & 0x7F,
            rig.get(1, NDAT1),
        ) {
            (1, 0, 0) => Fifo0,
            (0, 1, 0) => Fifo1,
            (0, 0, 0) => Nowhere,
            (0, 0, n) => Buffer(n.trailing_zeros()),
            other => panic!("{id:X} in several places: {other:?}"),
        };
        assert_eq!(found, expected, "{id:X}");
        for (status, acknowledge) in [(RXF0S, RXF0A), (RXF1S, RXF1A)] {
            let index = rig.get(1, status) >> 8 & 0x3F;
            rig.set(1, acknowledge, index);
        }
        rig.set(1, NDAT1, !0);
    }
}

/// The FIFO use of iLLD_TC397_ADS_CAN_Gateway_ISR: put index, then a request for that buffer.
#[test]
fn transmit_fifo_keeps_its_order_and_reports_empty() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    // One dedicated buffer and a FIFO of three.
    rig.configure(0, &[(TXBC, 3 << 24 | 1 << 16 | (ram(0) + TX_BUFFERS))]);
    rig.set(0, IE, 1 << 11);
    rig.set(0, GRINT2, 5 << 24);
    rig.loop_back(0);
    rig.init_node(1, false);
    rig.loop_back(1);
    assert_eq!(rig.get(0, TXFQS), 3 | 1 << 8 | 1 << 16);

    // Falling priority from the first to the last would reverse them in a queue.
    for id in [0x300, 0x200, 0x100] {
        let put = rig.get(0, TXFQS) >> 16 & 0x1F;
        rig.fill(0, put, id, [0; 2]);
        rig.set(0, TXBAR, 1 << put);
    }
    assert_eq!(rig.get(0, TXFQS) >> 21 & 1, 1, "full");
    assert_eq!(rig.get(0, TXFQS) & 0x3F, 0, "no free element");
    rig.run_bits(400);
    let order: Vec<_> = std::iter::from_fn(|| rig.take_fifo0(1)).collect();
    assert_eq!(order, [0x300, 0x200, 0x100]);
    assert_eq!(rig.lines(), [5]);
    assert_eq!(rig.get(0, TXFQS), 3 | 1 << 8 | 1 << 16);
}

#[test]
fn transmit_queue_sends_the_lowest_identifier_first() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.configure(0, &[(TXBC, 1 << 30 | 4 << 24 | (ram(0) + TX_BUFFERS))]);
    rig.loop_back(0);
    rig.init_node(1, false);
    rig.loop_back(1);
    for id in [0x300, 0x200, 0x100] {
        let put = rig.get(0, TXFQS) >> 16 & 0x1F;
        rig.fill(0, put, id, [0; 2]);
        rig.set(0, TXBAR, 1 << put);
        // All three wait before the node has joined the bus.
    }
    rig.run_bits(450);
    let order: Vec<_> = std::iter::from_fn(|| rig.take_fifo0(1)).collect();
    assert_eq!(order, [0x100, 0x200, 0x300]);
}

/// A lost message sets its flag and leaves the FIFO as it was, or replaces the oldest one.
#[test]
fn receive_fifo_blocks_or_overwrites() {
    for overwrite in [false, true] {
        let mut rig = Rig::new();
        rig.init_node(0, false);
        rig.loop_back(0);
        rig.init_node(1, false);
        let mode = u32::from(overwrite) << 31;
        rig.configure(1, &[(RXF0C, mode | 2 << 24 | 3 << 16 | (ram(1) + FIFO0))]);
        rig.loop_back(1);
        let mut flags = Vec::new();
        for id in 1..=4 {
            rig.send(0, 0, id, [0; 2]);
            rig.run_bits(150);
            flags.push(rig.get(1, IR) & 0xF);
            rig.set(1, IR, 0xF);
        }
        // New, then new with watermark, then new with full.
        assert_eq!(flags[..3], [0b0001, 0b0011, 0b0101]);
        assert_eq!(flags[3] & 0b1000 != 0, !overwrite, "lost");
        let order: Vec<_> = std::iter::from_fn(|| rig.take_fifo0(1)).collect();
        assert_eq!(order, if overwrite { [2, 3, 4] } else { [1, 2, 3] });
    }
}

#[test]
fn transmit_events_carry_the_marker() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.set(0, GRINT1, 7);
    rig.set(0, IE, 1 << 12);
    rig.loop_back(0);
    rig.init_node(1, false);
    rig.loop_back(1);
    rig.fill(0, 1, 0x123, [0; 2]);
    let at = Rig::tx_buffer(0, 1) + 4;
    rig.write(at, 0xA5 << 24 | 1 << 23 | 8 << 16);
    rig.set(0, TXBAR, 2);
    rig.run_bits(150);
    assert_eq!(rig.lines(), [7]);
    assert_eq!(rig.get(0, TXEFS), 1 | 1 << 16);
    let event = ram(0) + TX_EVENTS;
    assert_eq!(rig.read(event), 0x123 << 18);
    assert_eq!(rig.read(event + 4), 0xA5 << 24 | 1 << 22 | 8 << 16);
    rig.set(0, TXEFA, 0);
    assert_eq!(rig.get(0, TXEFS), 1 << 8 | 1 << 16);
}

#[test]
fn cancellation_takes_a_waiting_request_back() {
    let mut rig = Rig::new();
    rig.init_node(0, false);
    rig.set(0, TXBCIE, 3);
    rig.loop_back(0);
    rig.init_node(1, false);
    rig.loop_back(1);
    rig.send(0, 0, 0x10, [0; 2]);
    rig.send(0, 1, 0x20, [0; 2]);
    rig.run_bits(30);
    // Buffer 0 is on the bus and completes. Buffer 1 has not started.
    rig.set(0, TXBCR, 3);
    assert_eq!(rig.get(0, TXBCF), 2);
    assert_eq!(rig.get(0, TXBRP), 1);
    rig.run_bits(300);
    assert_eq!((rig.get(0, TXBTO), rig.get(0, TXBCF)), (1, 3));
    assert_eq!(rig.get(0, IR) >> 9 & 3, 3, "TC and TCF");
    assert_eq!(rig.take_fifo0(1), Some(0x10));
    assert_eq!(rig.take_fifo0(1), None);
}
