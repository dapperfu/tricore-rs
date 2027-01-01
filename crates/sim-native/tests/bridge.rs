//! The CAN bridge with a scripted port, and the firmware `can_pads`, which sends the frame 0x777
//! once from P20.8 and expects it on P14.1.

use sim_board::{
    Action, Board, BoardOptions, CanFormat, CanFrame, CanNode, CanPads, Stimulus, parse_frame,
};
use sim_kernel::SimTime;
use sim_mcu::{Boot, Silent};
use sim_native::{CanBridge, CanPort, HostEvent, replay};
use std::cell::RefCell;
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::rc::Rc;
use tricore_debug::Firmware;

const MS: u64 = 1_000_000_000;
const US: u64 = 1_000_000;
const FRAME: &str = "777#1AC0CAC011BA5EBA";

#[derive(Default)]
struct Wire {
    /// From the host, not read yet.
    waiting: VecDeque<HostEvent>,
    sent: Vec<CanFrame>,
    refusal: Option<ErrorKind>,
}

#[derive(Clone, Default)]
struct Port(Rc<RefCell<Wire>>);

impl Port {
    fn give(&self, text: &str) {
        let frame = parse_frame(text).unwrap();
        self.0
            .borrow_mut()
            .waiting
            .push_back(HostEvent::Frame(frame));
    }
    fn sent(&self) -> Vec<CanFrame> {
        self.0.borrow().sent.clone()
    }
    fn refuse(&self, refusal: Option<ErrorKind>) {
        self.0.borrow_mut().refusal = refusal;
    }
}

impl CanPort for Port {
    fn receive(&mut self) -> io::Result<Option<HostEvent>> {
        Ok(self.0.borrow_mut().waiting.pop_front())
    }
    fn send(&mut self, frame: &CanFrame) -> io::Result<()> {
        let mut wire = self.0.borrow_mut();
        if let Some(kind) = wire.refusal {
            return Err(kind.into());
        }
        wire.sent.push(*frame);
        Ok(())
    }
}

#[derive(Clone, Default)]
struct Log(Rc<RefCell<Vec<u8>>>);

impl io::Write for Log {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const NODE: CanNode = CanNode {
    bit_rate: 500_000,
    data_rate: Some(2_000_000),
    silent: false,
    crowd: true,
};

/// The second transceiver is on the same network when `wired` is set.
fn board(wired: bool) -> Board {
    let firmware = Firmware::parse(tricore_firmware::CAN_PADS).unwrap();
    let second = CanPads {
        network: "CAN".into(),
        txd: "P14.0".into(),
        rxd: "P14.1".into(),
    };
    let options = BoardOptions {
        boot: Boot::Entry(firmware.image.entry.unwrap()),
        unplugged: vec!["USB_UART".into()],
        transceivers: wired.then_some(second).into_iter().collect(),
        ..BoardOptions::default()
    };
    let mut board = Board::new("KIT_A2G_TC375_LITE", options).unwrap();
    for block in firmware.image.blocks() {
        board.mcu_mut().load(block.address, &block.data).unwrap();
    }
    board.reset().unwrap();
    for pad in ["P20.8", "P20.7"] {
        board.watch(pad).unwrap();
    }
    board
}

fn bridge(board: &mut Board, port: &Port) -> CanBridge<Port> {
    CanBridge::new(board, "CAN", NODE, port.clone(), None).unwrap()
}

fn run(board: &mut Board, bridge: &mut CanBridge<Port>, until: u64) {
    while board.now().0 < until {
        bridge.pump(board);
        let next = SimTime(board.now().0 + 100 * US);
        board.run_until(next, &mut Silent).unwrap();
    }
    bridge.pump(board);
}

#[test]
fn a_frame_of_the_firmware_leaves_through_the_pads_once() {
    let (mut b, port) = (board(true), Port::default());
    let mut link = bridge(&mut b, &port);
    run(&mut b, &mut link, 5 * MS);
    assert_eq!(port.sent(), [parse_frame(FRAME).unwrap()]);
    assert_eq!((link.stats().sent, link.stats().problems()), (1, 0));
}

#[test]
fn an_open_transmit_pad_keeps_the_frame_from_the_host() {
    let (mut b, port) = (board(true), Port::default());
    let open = Action::Fault("P20.8".into(), "open".parse().unwrap());
    b.apply(&open).unwrap();
    let mut link = bridge(&mut b, &port);
    run(&mut b, &mut link, 5 * MS);
    assert!(port.sent().is_empty());
}

/// The bridge is the only other node. Without it the frame is repeated, because nobody
/// acknowledges it.
#[test]
fn the_bridge_acknowledges_as_a_node_of_the_host_bus() {
    let edges = |b: &Board| b.trace().wave("P20.8").unwrap().changes.len();
    let mut alone = board(false);
    alone.run_until(SimTime(5 * MS), &mut Silent).unwrap();
    let (mut b, port) = (board(false), Port::default());
    let mut link = bridge(&mut b, &port);
    run(&mut b, &mut link, 5 * MS);
    assert_eq!(port.sent().len(), 1);
    assert!(edges(&alone) > 5 * edges(&b));
}

#[test]
fn host_frames_arrive_as_bits_and_a_recording_repeats_them() {
    let (port, log) = (Port::default(), Log::default());
    let mut live = board(true);
    let record = Some(Box::new(log.clone()) as Box<dyn io::Write>);
    let mut link = CanBridge::new(&mut live, "CAN", NODE, port.clone(), record).unwrap();
    for (n, text) in ["123#11", "1ABCDEF0#", "123#R", "123##1AABB"]
        .iter()
        .enumerate()
    {
        port.give(text);
        run(
            &mut live,
            &mut link,
            (n as u64 + 1) * MS + n as u64 * 7 * US,
        );
    }
    run(&mut live, &mut link, 6 * MS);
    let stats = link.stats();
    assert_eq!((stats.admitted, stats.delivered), (4, 4));
    // Frames of the host do not go back to it.
    assert_eq!(port.sent(), [parse_frame(FRAME).unwrap()]);
    let wave = |b: &Board| b.trace().wave("P20.7").unwrap().changes.clone();
    assert!(wave(&live).len() > 100);

    let recording = log.0.borrow().clone();
    let mut again = board(true);
    assert_eq!(replay(&mut again, &recording[..]).unwrap(), 4);
    again.run_until(live.now(), &mut Silent).unwrap();
    assert_eq!(wave(&again), wave(&live));
    assert_eq!(again.can().unwrap().log(), live.can().unwrap().log());
}

#[test]
fn a_bad_recording_schedules_nothing() {
    let joined = r#"{"network":"CAN","node":{"bit_rate":500000,"data_rate":null,"silent":false,"crowd":true}}"#;
    let line = |time: u64, network: &str, more: &str| {
        format!(
            r#"{{"network":"{network}","frame":{{"time":"{time}","id":1,"data":"00","source":"external"{more}}}}}"#
        )
    };
    for (bad, number) in [
        (vec![line(5, "CAN", "")], "line 1"),
        (
            vec![joined.into(), line(5, "CAN", ""), line(4, "CAN", "")],
            "line 3",
        ),
        (
            vec![joined.into(), line(5, "CAN", ""), line(6, "no", "")],
            "line 3",
        ),
        (
            vec![joined.into(), line(5, "CAN", ",\"fd\":true")],
            "line 2",
        ),
        (
            vec![joined.into(), line(5, "CAN", ""), "x".into()],
            "line 3",
        ),
    ] {
        let mut b = board(true);
        let text = bad.join("\n");
        let error = replay(&mut b, text.as_bytes()).unwrap_err().to_string();
        assert!(error.starts_with(number), "{error}");
        b.run_until(SimTime(MS / 2), &mut Silent).unwrap();
        assert!(b.can().unwrap().log().is_empty());
    }
}

#[test]
fn a_busy_host_interface_gets_the_frame_later() {
    let (mut b, port) = (board(true), Port::default());
    let mut link = bridge(&mut b, &port);
    port.refuse(Some(ErrorKind::WouldBlock));
    run(&mut b, &mut link, 5 * MS);
    assert_eq!((link.stats().sent, link.stats().problems()), (0, 0));
    assert!(link.finish(&b, false));
    port.refuse(None);
    assert!(!link.finish(&b, true));
    assert_eq!(port.sent().len(), 1);
}

#[test]
fn frames_that_the_host_refuses_are_counted() {
    for (refusal, last) in [
        (ErrorKind::NetworkDown, "down"),
        (ErrorKind::WouldBlock, "no more"),
    ] {
        let (mut b, port) = (board(true), Port::default());
        let mut link = bridge(&mut b, &port);
        port.refuse(Some(refusal));
        run(&mut b, &mut link, 5 * MS);
        link.finish(&b, true);
        let stats = link.stats();
        assert_eq!((stats.sent, stats.dropped_out), (0, 1));
        let text = stats.last_problem.as_deref().unwrap();
        assert!(text.contains(last), "{text}");
    }
}

#[test]
fn losses_and_problems_of_the_host_are_counted() {
    let (mut b, port) = (board(true), Port::default());
    let mut link = bridge(&mut b, &port);
    let problem = HostEvent::Problem("bus-off".into());
    port.0
        .borrow_mut()
        .waiting
        .extend([HostEvent::Lost(7), problem]);
    link.pump(&mut b);
    let stats = link.stats();
    assert_eq!((stats.dropped_in, stats.errors), (7, 1));
    assert_eq!(stats.last_problem.as_deref(), Some("bus-off"));
}

/// The output of the transmit pad is stuck at low, so the bus is never free. A short to ground would
/// not do: against the driver of the pad it gives contention, which the transceiver takes as high.
#[test]
fn a_blocked_bus_overflows_visibly() {
    let (mut b, port) = (board(true), Port::default());
    let stuck = Action::Fault("P20.8".into(), "stuck0".parse().unwrap());
    // The transceiver leaves its standby mode at about 0.8 ms.
    b.schedule(SimTime(MS / 2), stuck).unwrap();
    let mut link = bridge(&mut b, &port);
    run(&mut b, &mut link, 2 * MS);
    for _ in 0..1100 {
        port.give("123#");
    }
    run(&mut b, &mut link, 4 * MS);
    let stats = link.stats();
    assert_eq!((stats.admitted, stats.dropped_in), (1000, 100));
    assert_eq!(stats.delivered, 0);
}

/// Short disturbances destroy every attempt of the outside node to send.
#[test]
fn bus_off_is_counted() {
    let options = BoardOptions {
        boot: Boot::Entry(0x7000_0000),
        ..BoardOptions::default()
    };
    let (mut b, port) = (
        Board::new("KIT_A2G_TC375_LITE", options).unwrap(),
        Port::default(),
    );
    b.apply(&Action::Press("RESET".into())).unwrap();
    b.apply(&Action::Set("P20.6".into(), Stimulus::Low))
        .unwrap();
    for n in 1..200 {
        let at = |t| SimTime(n * 60 * US + t);
        let set = |level| Action::Set("P20.8".into(), level);
        b.schedule(at(0), set(Stimulus::Low)).unwrap();
        b.schedule(at(2 * US), set(Stimulus::High)).unwrap();
    }
    let mut link = bridge(&mut b, &port);
    // Dominant bits up to the data, so a disturbance is no lost arbitration.
    port.give("000#FFFFFFFFFFFFFFFF");
    run(&mut b, &mut link, 12 * MS);
    let stats = link.stats();
    assert!(stats.bus_off >= 1 && stats.bus_errors >= 32, "{stats:?}");
}

#[test]
fn classic_nodes_refuse_fd_frames() {
    let (mut b, port) = (board(true), Port::default());
    let node = CanNode {
        data_rate: None,
        ..NODE
    };
    let mut link = CanBridge::new(&mut b, "CAN", node, port.clone(), None).unwrap();
    port.give("123##1AABB");
    link.pump(&mut b);
    assert_eq!((link.stats().admitted, link.stats().dropped_in), (0, 1));
    let frame = parse_frame("123##1AABB").unwrap();
    assert!(matches!(frame.format, CanFormat::Fd { brs: true, .. }));
}
