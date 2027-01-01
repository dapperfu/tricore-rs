//! Real firmware on the lite kit: what it does must be seen at the pads and parts of the board.
//! The expected values are those of crates/tricore-firmware/README.md.

use sim_board::{
    Action, Board, BoardOptions, CAN_NETWORK, CanEntry, CanNode, CanPads, LedState, Level, PadMode,
    Stimulus, parse_frame,
};
use sim_kernel::SimTime;
use sim_mcu::{Boot, Observer, Silent, Stop};
use sim_nets::NetState;
use tricore_debug::Firmware;
use tricore_firmware as images;

const MS: u64 = 1_000_000_000;
const US: u64 = 1_000_000;

struct Bench {
    board: Board,
    firmware: Firmware,
}

fn bench_with(image: &[u8], mut options: BoardOptions) -> Bench {
    let firmware = Firmware::parse(image).unwrap();
    options.boot = Boot::Entry(firmware.image.entry.unwrap());
    let mut board = Board::new("KIT_A2G_TC375_LITE", options).unwrap();
    for block in firmware.image.blocks() {
        board.mcu_mut().load(block.address, &block.data).unwrap();
    }
    board.reset().unwrap();
    Bench { board, firmware }
}
fn bench(image: &[u8]) -> Bench {
    bench_with(image, BoardOptions::default())
}

impl Bench {
    fn until(&mut self, ps: u64) {
        let stop = self.board.run_until(SimTime(ps), &mut Silent).unwrap();
        assert_eq!(stop, Stop::Limit);
    }
    fn at(&mut self, ps: u64, action: Action) {
        self.board.schedule(SimTime(ps), action).unwrap();
    }
    fn led(&self, name: &str) -> LedState {
        let leds = self.board.leds();
        leds.iter().find(|l| l.name == name).unwrap().state
    }
    fn word(&self, symbol: &str) -> u32 {
        let address = self.firmware.symbols.by_name(symbol).unwrap().address;
        let mut bytes = [0; 4];
        assert!(self.board.mcu().peek(0, address, &mut bytes));
        u32::from_le_bytes(bytes)
    }
    fn no_trap(&self) {
        assert_eq!(self.word("trap_class"), u32::MAX);
    }
    /// Times of the edges of a watched pad in picoseconds.
    fn edges(&self, pad: &str) -> Vec<u64> {
        let wave = self.board.trace().wave(pad).unwrap();
        let edges = wave.edges(SimTime::ZERO, self.board.now());
        edges.iter().map(|(time, _)| time.0).collect()
    }
}

#[test]
fn blinky_keeps_the_time_of_the_stm_at_a_third_of_the_backup_clock() {
    let mut b = bench(images::BLINKY);
    b.board.watch("LED1").unwrap();
    b.until(1_510 * MS);
    assert_eq!(b.word("blinky_ticks"), 500 * 33_333);
    let edges = b.edges("P00.5");
    assert_eq!(edges.len(), 3);
    // 500 * 33 333 ticks of 30 ns.
    let nominal = 499_995 * US;
    for pair in edges.windows(2) {
        let error = (pair[1] - pair[0]).abs_diff(nominal);
        // One round of the polling loop.
        assert!(error <= 100_000, "{error} ps");
    }
    assert_eq!(b.led("LED1"), LedState::On);
    b.no_trap();
}

#[test]
fn blinky_irq_keeps_500_ms_of_the_pll() {
    let mut b = bench(images::BLINKY_IRQ);
    b.board.watch("LED1").unwrap();
    b.until(1_510 * MS);
    assert_eq!(b.word("led_toggles"), 3);
    let edges = b.edges("P00.5");
    assert_eq!(edges.len(), 3);
    for pair in edges.windows(2) {
        assert_eq!(pair[1] - pair[0], 500 * MS);
    }
    b.no_trap();
}

#[test]
fn a_button_reaches_the_led_through_the_pads() {
    let mut b = bench(images::BUTTON);
    b.at(2 * MS, Action::Press("BUTTON1".into()));
    b.at(3 * MS, Action::Release("BUTTON1".into()));
    b.until(MS);
    let row = b.board.pad_row("P00.7").unwrap();
    assert_eq!((row.mode, row.pull), (PadMode::Input, Some(true)));
    assert_eq!(b.led("LED2"), LedState::Off);
    b.until(2 * MS + 10 * US);
    assert_eq!(b.led("LED2"), LedState::On);
    assert_eq!(b.board.pad_row("P00.7").unwrap().from, ["BUTTON1"]);
    b.until(3 * MS + 10 * US);
    assert_eq!(b.led("LED2"), LedState::Off);
}

#[test]
fn defects_act_on_the_side_where_they_are() {
    let mut b = bench(images::BUTTON);
    b.until(MS);
    // The input sees the button, but the bond wire of the LED pad is open.
    let fault = Action::Fault("LED2".into(), "open".parse().unwrap());
    b.board.apply(&fault).unwrap();
    b.board.apply(&Action::Press("BUTTON1".into())).unwrap();
    b.until(2 * MS);
    assert_eq!(b.word("button_level"), 0);
    assert_eq!(b.led("LED2"), LedState::Off);
    b.board.apply(&Action::Repair("LED2".into())).unwrap();
    assert_eq!(b.led("LED2"), LedState::On);

    // A short between two pads: the button pulls LED1 low as well.
    assert_eq!(b.led("LED1"), LedState::Off);
    let short = Action::Fault("LED1".into(), "short:P00.7".parse().unwrap());
    b.board.apply(&short).unwrap();
    assert_eq!(b.led("LED1"), LedState::On);
    b.board.apply(&Action::Release("BUTTON1".into())).unwrap();
    b.until(3 * MS);
    assert_eq!((b.word("button_level"), b.led("LED1")), (1, LedState::Off));
}

#[test]
fn a_shorted_led_pad_is_a_conflict() {
    let mut b = bench(images::SELFTEST);
    b.until(MS);
    assert_eq!((b.word("test_result"), b.led("LED1")), (0, LedState::On));
    let short = Action::Fault("LED1".into(), "short:VDD".parse().unwrap());
    b.board.apply(&short).unwrap();
    let row = b.board.pad_row("P00.5").unwrap();
    assert_eq!(row.net, Level::Contention);
    assert_eq!(row.from, ["short to VDD"]);
    assert_eq!(row.problems, ["conflict: P00.5 low, short to VDD"]);
    assert_eq!(b.led("LED1"), LedState::Unknown);
}

#[test]
fn the_terminal_talks_to_the_uart() {
    let mut b = bench(images::UART_HELLO);
    b.at(5 * MS, Action::Uart(b"abc".to_vec()));
    b.until(4 * MS);
    assert_eq!(b.board.terminal().unwrap().bytes(), b"Hello TriCore\r\n");
    let row = b.board.pad_row("P14.0").unwrap();
    assert_eq!(row.function, "ALT2 ASCLIN0.TX");
    b.until(10 * MS);
    assert_eq!(b.board.terminal().unwrap().bytes(), b"Hello TriCore\r\nabc");
    assert_eq!(b.word("echoed"), 3);
}

#[test]
fn the_pwm_has_its_period_and_duty_at_the_pad() {
    let mut b = bench(images::PWM);
    b.board.watch("LED1").unwrap();
    b.until(20 * MS);
    let wave = b.board.trace().wave("P00.5").unwrap();
    let p = wave.periods(SimTime(5 * MS), SimTime(20 * MS)).unwrap();
    assert_eq!(p.total_ps, p.count * MS);
    // 1562 of 6250 ticks.
    assert_eq!(p.high_ps, p.count * 1562 * 160_000);
    let row = b.board.pad_row("P00.5").unwrap();
    assert_eq!(row.timer.as_deref(), Some("TOM1_4"));
}

#[test]
fn the_potentiometer_selects_the_leds() {
    let mut b = bench(images::ADC_LED);
    let volts = |uv| Action::Set("POT".into(), Stimulus::Volts(uv));
    let (on, off) = (LedState::On, LedState::Off);
    // The thresholds are at 1.1 V and 2.2 V of 3.3 V.
    let steps = [
        (1_000_000, 1241, on, off),
        (1_200_000, 1489, on, on),
        (2_100_000, 2606, on, on),
        (2_300_000, 2854, off, on),
    ];
    b.until(2 * MS);
    for (n, (uv, code, led1, led2)) in (3..).zip(steps) {
        b.board.apply(&volts(uv)).unwrap();
        b.until(n * MS);
        assert_eq!(b.word("adc_result"), code, "{uv}");
        assert_eq!((b.led("LED1"), b.led("LED2")), (led1, led2), "{uv}");
    }
}

fn two_nodes() -> BoardOptions {
    BoardOptions {
        unplugged: vec!["USB_UART".into()],
        transceivers: vec![CanPads {
            network: CAN_NETWORK.into(),
            txd: "P14.0".into(),
            rxd: "P14.1".into(),
        }],
        ..BoardOptions::default()
    }
}

#[test]
fn can_nodes_meet_on_the_bus() {
    let mut b = bench_with(images::CAN_PADS, two_nodes());
    let node = CanNode {
        bit_rate: 500_000,
        data_rate: None,
        silent: true,
        crowd: false,
    };
    b.board.join_can(None, node).unwrap();
    for pad in ["P20.8", "P14.0"] {
        b.board.watch(pad).unwrap();
    }
    b.until(3 * MS);
    assert_eq!((b.word("can_ok"), b.led("LED1")), (1, LedState::On));
    // Only the acknowledge bit of 2 us.
    let ack = b.edges("P14.0");
    assert_eq!(ack.len(), 2);
    assert_eq!(ack[1] - ack[0], 2 * US);
    // Every edge of the sender is at a multiple of the bit time.
    let sent = b.edges("P20.8");
    assert!(sent.iter().all(|t| (t - sent[0]).is_multiple_of(2 * US)));
    let log = b.board.can().unwrap().log();
    let frame = parse_frame("777#1AC0CAC011BA5EBA").unwrap();
    assert!(matches!(log, [(_, CanEntry::Received(f))] if *f == frame));
    b.no_trap();
}

#[test]
fn a_can_node_without_its_bus_fails() {
    let mut b = bench(images::CAN_PADS);
    b.until(3 * MS);
    assert_eq!((b.word("can_ok"), b.led("LED1")), (0, LedState::Off));
}

#[test]
fn an_open_drain_needs_a_resistor_and_notices_a_short() {
    let mut b = bench(images::OPEN_DRAIN);
    b.board.watch("P02.1").unwrap();
    b.until(100 * US);
    let row = b.board.pad_row("P02.1").unwrap();
    assert_eq!((row.mode, row.net), (PadMode::OpenDrain, Level::HighZ));
    assert_eq!(row.problems, ["open drain without a pull-up"]);

    let mut b = bench(images::OPEN_DRAIN);
    b.board.watch("P02.1").unwrap();
    b.board
        .apply(&Action::Set("P02.1".into(), Stimulus::PullUp))
        .unwrap();
    b.until(5 * MS);
    assert_eq!((b.word("od_read_released"), b.word("od_read_low")), (1, 0));
    assert_eq!((b.word("od_held"), b.led("LED1")), (0, LedState::Off));
    let short = Action::Fault("P02.1".into(), "stuck0".parse().unwrap());
    b.board.apply(&short).unwrap();
    b.until(7 * MS);
    assert_eq!((b.word("od_held"), b.led("LED1")), (1, LedState::On));
}

#[test]
fn a_saved_board_goes_on_in_the_same_way() {
    let run = |b: &mut Bench| {
        b.until(8 * MS);
        (
            b.board.terminal().unwrap().bytes(),
            b.board.trace().clone(),
            b.board.mcu().instructions(0),
        )
    };
    let prepare = || {
        let mut b = bench(images::UART_HELLO);
        b.board.watch("P14.0").unwrap();
        b
    };
    let mut first = prepare();
    first.at(3 * MS, Action::Uart(b"later".to_vec()));
    // In the middle of a character.
    first.until(MS + 7 * US);
    let saved = first.board.save().unwrap();
    let expected = run(&mut first);
    assert!(expected.0.ends_with(b"later"));
    let mut second = prepare();
    second.board.restore(&saved).unwrap();
    assert_eq!(run(&mut second), expected);
}

/// What the observer of a run sees of one net.
#[derive(Default)]
struct Levels(Vec<(u64, Level)>);
impl Observer for Levels {
    fn net_change(&mut self, t: SimTime, net: &str, state: NetState) {
        if net.ends_with("P00.7") {
            self.0.push((t.0, state.into()));
        }
    }
}

#[test]
fn a_change_between_runs_is_seen_once() {
    let mut b = bench(images::BUTTON);
    b.until(MS);
    b.board.apply(&Action::Press("BUTTON1".into())).unwrap();
    let mut seen = Levels::default();
    b.board.run_until(SimTime(2 * MS), &mut seen).unwrap();
    assert_eq!(seen.0, [(MS, Level::Low)]);
    b.at(2 * MS, Action::Release("BUTTON1".into()));
    b.board.run_until(SimTime(3 * MS), &mut seen).unwrap();
    assert_eq!(seen.0, [(MS, Level::Low), (2 * MS, Level::High)]);
}

#[test]
fn slices_do_not_change_the_result() {
    let trace = |slice: u64| {
        let mut b = bench(images::PWM);
        b.board.watch("LED1").unwrap();
        b.at(1_234_567, Action::Press("BUTTON1".into()));
        for n in 1..=(4 * MS / slice) {
            b.until(n * slice);
        }
        b.board.trace().clone()
    };
    assert_eq!(trace(4 * MS), trace(50 * US));
}
