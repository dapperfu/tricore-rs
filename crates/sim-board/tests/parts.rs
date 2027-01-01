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

/// A master on the two lines of the EEPROM, made of stimuli.
///
/// Requirements: None
/// Plans: 37@plans/20270101_151936_i2c-eeprom.md
struct Wires(Board);

impl Wires {
    fn put(&mut self, pad: &str, high: bool) {
        // Open drain: the resistors of the board make the high level.
        let value = if high { Stimulus::Open } else { Stimulus::Low };
        set(&mut self.0, pad, value);
        pass(&mut self.0, US);
    }
    fn scl(&mut self, high: bool) {
        self.put("P13.1", high);
    }
    fn sda(&mut self, high: bool) {
        self.put("P13.2", high);
    }
    fn start(&mut self) {
        self.sda(true);
        self.scl(true);
        self.sda(false);
        self.scl(false);
    }
    fn stop(&mut self) {
        self.sda(false);
        self.scl(true);
        self.sda(true);
    }
    fn bit(&mut self, high: bool) -> bool {
        self.sda(high);
        self.scl(true);
        let level = level(&self.0, "P13.2") == Level::High;
        self.scl(false);
        level
    }
    /// Returns whether the part acknowledges.
    fn send(&mut self, byte: u8) -> bool {
        (0..8).rev().for_each(|n| {
            self.bit(byte >> n & 1 != 0);
        });
        !self.bit(true)
    }
    fn write(&mut self, bytes: &[u8]) -> bool {
        self.start();
        let all = bytes.iter().all(|b| self.send(*b));
        self.stop();
        all
    }
    fn read(&mut self, address: u8, count: usize) -> Vec<u8> {
        self.start();
        assert!(self.send(0xA0) && self.send(address));
        self.start();
        assert!(self.send(0xA1));
        let byte = |w: &mut Self, last| {
            let byte = (0..8).fold(0, |b, _| b << 1 | u8::from(w.bit(true)));
            w.bit(last);
            byte
        };
        let bytes = (1..=count).map(|n| byte(self, n == count)).collect();
        self.stop();
        bytes
    }
}

#[test]
fn the_eeprom_keeps_pages_and_has_an_address() {
    let mut w = Wires(held(BoardOptions::default()));
    assert_eq!(level(&w.0, "P13.1"), Level::High);
    assert_eq!(w.read(0xFA, 6), [0x00, 0x04, 0xA3, 0x12, 0x34, 0x56]);
    // The fourth byte is past the end of the page and lands at its beginning.
    assert!(w.write(&[0xA0, 0x15, 1, 2, 3, 4]));
    assert!(!w.write(&[0xA0]), "the write cycle runs");
    pass(&mut w.0, 5000 * US);
    assert!(w.write(&[0xA0]));
    assert_eq!(w.read(0x10, 8), [4, 0xFF, 0xFF, 0xFF, 0xFF, 1, 2, 3]);
    // Reading goes on at the beginning of the memory.
    assert_eq!(w.read(0xFF, 2), [0x56, 0xFF]);

    // The upper half does not change.
    assert!(w.write(&[0xA0, 0xFA, 9]));
    assert_eq!(w.read(0xFA, 1), [0]);
    // Another device is meant.
    assert!(!w.write(&[0x90]));
    // A repeated start instead of a stop condition drops the data.
    w.start();
    assert!([0xA0, 0x00, 7].into_iter().all(|b| w.send(b)));
    assert_eq!(w.read(0x00, 1), [0xFF]);

    w.0.apply(&Action::Release("RESET".into())).unwrap();
    assert_eq!(w.0.eeprom("EEPROM").unwrap().memory()[0x15], 1);
}

#[test]
fn without_the_eeprom_the_lines_stay_high() {
    let options = BoardOptions {
        unplugged: vec!["EEPROM".into()],
        ..BoardOptions::default()
    };
    let mut w = Wires(held(options));
    assert_eq!(level(&w.0, "P13.2"), Level::High);
    assert!(!w.write(&[0xA0]));
    assert!(w.0.eeprom("EEPROM").is_none());
}
