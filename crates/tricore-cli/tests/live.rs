//! Links to CAN interfaces of the host. Nothing here creates an interface or opens a real one.

use serde_json::Value;
use sim_board::{CanFrame, frame_text, parse_frame};
use sim_native::{CanPort, HostCan, HostEvent, SocketCan};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const INTERFACE: &str = "vcan1";
/// What the firmware `can_pads` sends.
const FRAME: &str = "777#1AC0CAC011BA5EBA";
/// The second node of the chip, on pads that the board uses for something else.
const SECOND: [&str; 2] = ["--unplug=USB_UART", "--transceiver=P14.0,P14.1"];

fn command(args: &[&str]) -> Command {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut command = Command::new(env!("CARGO_BIN_EXE_tricore-sim"));
    command.args(["run", "crates/tricore-firmware/elf/can_pads.elf"]);
    command.args(SECOND).args(args).current_dir(root);
    command
}
fn bad(args: &[&str]) -> String {
    let out = command(args).output().unwrap();
    assert_eq!(out.status.code(), Some(2), "{args:?}");
    String::from_utf8(out.stderr).unwrap()
}
fn json(out: &Output) -> Value {
    assert!(out.status.success(), "{out:?}");
    serde_json::from_slice(&out.stdout).unwrap()
}
/// Says that a test did not run. The test harness would hide `eprintln!`.
fn skip(e: &std::io::Error) {
    let _ = writeln!(std::io::stderr(), "NOT RUN: {e}");
}

fn scratch(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_file(&path);
    path
}

#[test]
fn wrong_links_are_refused() {
    for (args, text) in [
        (&["--can=X=vcan1"][..], "no CAN network `X`; known: CAN"),
        (&["--can=vcan1"], "expected NETWORK=INTERFACE"),
        (&["--can=CAN=vcan1", "--can=CAN=vcan0"], "given twice"),
        (&["--can=CAN=vcan1", "--can-host=CAN=vcan1"], "not both"),
        (
            &[
                "--can-host=CAN=vcan1",
                "--transceiver=P15.0,P15.1",
                "--transceiver=B=P02.0,P02.1",
            ],
            "leaves out the network `B`",
        ),
        (
            &["--can=CAN=vcan4711"],
            "does not exist. Try: sudo ip link add dev vcan4711 type vcan",
        ),
        (&["--can=CAN=lo"], "CAN interface 'lo' does not exist"),
        (&["--allow-physical-can"], "needs --can"),
        (&["--can-record=x"], "needs --can"),
        (&["--can=CAN=vcan1", "--can-replay=x"], "does not go with"),
        (
            &["--can=CAN=vcan1", "--can-rate=500k", "--can-send=123#"],
            "is linked to the host",
        ),
        (&["--pace=slow"], "expected wall or fast"),
    ] {
        let errors = bad(args);
        assert!(errors.contains(text), "{args:?}: {errors}");
    }
}

/// The frames that `port` gets until `done` or for 20 s.
fn listen(port: &mut SocketCan, mut done: impl FnMut(&CanFrame) -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(20);
    while Instant::now() < end {
        match port.receive().unwrap() {
            Some(HostEvent::Frame(f)) if done(&f) => return true,
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    false
}

#[test]
fn a_run_with_a_host_interface_can_be_repeated() {
    let mut port = match SocketCan::open(INTERFACE, HostCan::VirtualOnly) {
        Ok(port) => port,
        Err(e) => return skip(&e),
    };
    let file = scratch("live.canlog");
    let file = file.to_str().unwrap();
    let common = ["--json", "--time=400ms", "--watch=P20.7"];
    let start = Instant::now();
    let child = command(&common)
        .args([&format!("--can=CAN={INTERFACE}"), "--can-record", file])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let wanted = parse_frame(FRAME).unwrap();
    let seen = listen(&mut port, |f| *f == wanted);
    let frames =
        ["1E375C01#0102", "1E375C02#R", "1E375C03##1A5A5"].map(|t| parse_frame(t).unwrap());
    for f in &frames {
        port.send(f).unwrap();
    }
    let out = child.wait_with_output().unwrap();
    assert!(seen, "{out:?}");
    // Real time, apart from what the start of the program takes.
    assert!(start.elapsed() >= Duration::from_millis(390));
    let live = json(&out);
    assert_eq!(live["reproducible"], false);
    assert_eq!(live["live"][0]["to_host"], 1);
    let events = live["can"].as_array().unwrap();
    for f in &frames {
        let text = format!("sent {}", frame_text(f));
        let count = events.iter().filter(|e| e["event"] == text.as_str());
        assert_eq!(count.count(), 1, "{text}: {events:?}");
    }

    let again = command(&common).args(["--can-replay", file]).output();
    let again = json(&again.unwrap());
    assert_eq!(again["reproducible"], true);
    for part in ["can", "watched", "cores", "seconds"] {
        assert_eq!(again[part], live[part], "{part}");
    }

    // A recording is not overwritten.
    let errors = bad(&[&format!("--can=CAN={INTERFACE}"), "--can-record", file]);
    assert!(errors.contains("exists"), "{errors}");
}

/// The bit rate of the node does not fit, so the firmware gets no acknowledgement.
#[test]
fn a_link_with_a_wrong_bit_rate_says_so() {
    let link = format!("--can=CAN={INTERFACE}");
    if let Err(e) = SocketCan::open(INTERFACE, HostCan::VirtualOnly) {
        return skip(&e);
    }
    let args = [link.as_str(), "--can-rate=250k", "--time=5ms"];
    let out = command(&args).output().unwrap();
    let errors = String::from_utf8(out.stderr).unwrap();
    assert!(errors.contains("errors on the simulated bus"), "{errors}");
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("0 frames to the host"), "{text}");
}
