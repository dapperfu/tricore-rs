//! Parts on the pads of a chip that is held in reset, so that only the test drives them.

use periph_serial::wire::SpiFormat;
use sim_board::{Action, Board, BoardOptions, LedState, Level, Stimulus};
use sim_kernel::SimTime;
use sim_mcu::Silent;

const US: u64 = 1_000_000;

fn held(options: BoardOptions) -> Board {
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
    board.run_until(until, &mut Silent).unwrap();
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
