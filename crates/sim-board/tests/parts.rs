//! Parts on the pads of a chip that is held in reset, so that only the test drives them.

use periph_can::CanError;
use periph_serial::wire::SpiFormat;
use sim_board::{
    Action, Board, BoardOptions, CanEntry, CanNode, CanPads, LedState, Level, Stimulus, parse_frame,
};
use sim_kernel::SimTime;
use sim_mcu::{Boot, Silent, Stop};

const US: u64 = 1_000_000;

fn held(mut options: BoardOptions) -> Board {
    // There is no program, and none runs.
    options.boot = Boot::Entry(0x7000_0000);
    let mut board = Board::new("KIT_A2G_TC375_LITE", options).unwrap();
    board.apply(&Action::Press("RESET".into())).unwrap();
    board
}

fn set(board: &mut Board, pad: &str, value: Stimulus) {
    board.apply(&Action::Set(pad.into(), value)).unwrap();
}
fn level(board: &Board, pad: &str) -> Level {
    board.net_state(pad).unwrap().into()
}
fn pass(board: &mut Board, ps: u64) {
    let until = SimTime(board.now().0 + ps);
    let stop = board.run_until(until, &mut Silent).unwrap();
    assert!(matches!(stop, Stop::Limit | Stop::Idle), "{stop:?}");
}

#[test]
fn an_led_needs_current() {
    let mut b = held(BoardOptions::default());
    let led = |b: &Board| b.leds()[0].state;
    set(&mut b, "LED1", Stimulus::Low);
    assert_eq!(led(&b), LedState::On);
    set(&mut b, "LED1", Stimulus::High);
    assert_eq!(led(&b), LedState::Off);
    set(&mut b, "LED1", Stimulus::Open);
    assert_eq!(led(&b), LedState::Off);
}

#[test]
fn a_wire_joins_two_pads_until_it_is_cut() {
    let mut b = held(BoardOptions::default());
    let wire = |closed| Action::Wire("P02.0".into(), "P02.1".into(), closed);
    set(&mut b, "P02.0", Stimulus::Low);
    b.apply(&wire(true)).unwrap();
    assert_eq!(level(&b, "P02.1"), Level::Low);
    set(&mut b, "P02.1", Stimulus::High);
    assert_eq!(level(&b, "P02.0"), Level::Contention);
    b.apply(&wire(false)).unwrap();
    assert_eq!(level(&b, "P02.0"), Level::Low);
    assert_eq!(level(&b, "P02.1"), Level::High);
}

#[test]
fn unknown_names_are_refused() {
    let mut b = held(BoardOptions::default());
    for action in [
        Action::Press("BUTTON9".into()),
        Action::Press("LED1".into()),
        Action::Set("P99.0".into(), Stimulus::Low),
        Action::Repair("X".into()),
    ] {
        assert!(b.apply(&action).is_err(), "{action:?}");
        assert!(b.schedule(b.now(), action).is_err());
    }
    assert!(Board::new("KIT", BoardOptions::default()).is_err());
}

#[test]
fn an_spi_device_exchanges_words() {
    let mut b = held(BoardOptions::default());
    let pads = ["P02.2", "P02.3", "P02.4", "P02.5"];
    set(&mut b, "P02.2", Stimulus::High);
    set(&mut b, "P02.3", Stimulus::Low);
    b.add_spi("sensor", pads, SpiFormat::MODE_0, &[0xA6])
        .unwrap();
    set(&mut b, "P02.2", Stimulus::Low);
    pass(&mut b, US);
    let (sent, mut read) = (0x35u32, 0);
    for bit in (0..8).rev() {
        let data = match sent >> bit & 1 {
            1 => Stimulus::High,
            _ => Stimulus::Low,
        };
        set(&mut b, "P02.4", data);
        pass(&mut b, US);
        // Mode 0 samples at the rising edge.
        read = read << 1 | u32::from(level(&b, "P02.5") == Level::High);
        set(&mut b, "P02.3", Stimulus::High);
        pass(&mut b, US);
        set(&mut b, "P02.3", Stimulus::Low);
        pass(&mut b, US);
    }
    assert_eq!(read, 0xA6);
    let received = b.spi("sensor").unwrap().received();
    assert_eq!(received.iter().map(|r| r.1).collect::<Vec<_>>(), [sent]);
}

fn node(crowd: bool) -> CanNode {
    CanNode {
        bit_rate: 500_000,
        data_rate: Some(2_000_000),
        silent: false,
        crowd,
    }
}

#[test]
fn a_frame_from_outside_arrives_as_bits() {
    let mut b = held(BoardOptions::default());
    b.watch("P20.7").unwrap();
    // The transceiver leaves its standby mode.
    set(&mut b, "P20.6", Stimulus::Low);
    b.join_can(None, node(true)).unwrap();
    let frame = parse_frame("555#").unwrap();
    b.apply(&Action::Can(None, frame)).unwrap();
    assert_eq!(b.can().unwrap().pending(), 1);
    pass(&mut b, 200 * US);
    assert_eq!(b.can().unwrap().pending(), 0);
    let log = b.can().unwrap().log();
    assert!(matches!(log, [(_, CanEntry::Sent(f))] if *f == frame));
    let edges = b.trace().wave("P20.7").unwrap();
    let edges = edges.edges(SimTime::ZERO, b.now());
    // SOF, 1010101 0101, then RTR, IDE, r0 and the data length are dominant.
    let first = edges[0].0.0;
    for (n, (time, high)) in edges.iter().take(11).enumerate() {
        assert_eq!((time.0 - first, *high), (n as u64 * 2 * US, n % 2 == 1));
    }
}

#[test]
fn a_node_without_company_gets_no_acknowledgement() {
    let mut b = held(BoardOptions::default());
    b.join_can(None, node(false)).unwrap();
    let frame = parse_frame("123#01").unwrap();
    b.apply(&Action::Can(None, frame)).unwrap();
    pass(&mut b, 2000 * US);
    let bus = b.can().unwrap();
    assert_eq!(bus.pending(), 1);
    assert!(!bus.log().is_empty());
    let errors = bus.log().iter();
    assert!(
        errors
            .map(|(_, e)| e)
            .all(|e| matches!(e, CanEntry::Error(CanError::Ack)))
    );
}

#[test]
fn can_networks_are_apart() {
    let other = CanPads {
        network: "B".into(),
        txd: "P14.0".into(),
        rxd: "P14.1".into(),
    };
    let mut b = held(BoardOptions {
        unplugged: vec!["USB_UART".into()],
        transceivers: vec![other],
        ..BoardOptions::default()
    });
    assert_eq!(b.can_networks(), ["B", "CAN"]);
    assert_eq!(b.default_network(), Some("CAN"));
    b.join_can(Some("B"), node(true)).unwrap();
    assert!(b.join_can(Some("B"), node(true)).is_err());
    assert!(b.join_can(Some("C"), node(true)).is_err());
    let send = |network: &str| {
        let frame = parse_frame("123#").unwrap();
        Action::Can(Some(network.into()), frame)
    };
    b.watch("P14.1").unwrap();
    b.watch("P20.7").unwrap();
    assert!(b.schedule(b.now(), send("CAN")).is_err());
    b.schedule(b.now(), send("B")).unwrap();
    pass(&mut b, 200 * US);
    assert!(!b.trace().wave("P14.1").unwrap().changes.is_empty());
    assert!(b.trace().wave("P20.7").unwrap().changes.is_empty());
}
