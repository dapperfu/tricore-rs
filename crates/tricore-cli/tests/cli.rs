//! The program as a user calls it.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}
fn elf(name: &str) -> String {
    let path = format!("crates/tricore-firmware/elf/{name}.elf");
    root().join(path).to_str().unwrap().to_owned()
}
fn call(args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_tricore-sim"));
    command.args(args).current_dir(root()).output().unwrap()
}
/// Standard output of a call that succeeds without complaints.
fn good(args: &[&str]) -> String {
    let out = call(args);
    let errors = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && errors.is_empty(), "{errors}");
    String::from_utf8(out.stdout).unwrap()
}
/// Exit status and standard error of a call that fails.
fn bad(args: &[&str]) -> (i32, String) {
    let out = call(args);
    let errors = String::from_utf8(out.stderr).unwrap();
    (out.status.code().unwrap(), errors)
}
/// A file in the folder of this test run.
fn scratch(name: &str, text: &str) -> String {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    std::fs::write(&path, text).unwrap();
    path.to_str().unwrap().to_owned()
}
fn has(text: &str, part: &str) {
    assert!(text.contains(part), "`{part}` is not in:\n{text}");
}

#[test]
fn version_and_help() {
    assert!(good(&["--version"]).starts_with("tricore-sim 0."));
    let help = good(&["--help"]);
    for name in [
        "run",
        "test",
        "pads",
        "gdb",
        "disasm",
        "inspect",
        "devices",
        "boards",
        "capabilities",
    ] {
        has(&help, &format!("\n  {name} "));
        has(
            &good(&[name, "--help"]),
            &format!("Usage: tricore-sim {name}"),
        );
    }
}

#[test]
fn run_shows_leds_and_the_end() {
    let button = "--press=BUTTON1@2ms..3ms";
    let out = good(&["run", &elf("button"), "--time", "5ms", button]);
    let lines: Vec<_> = out.lines().collect();
    assert!(lines[1].starts_with("  0.00200") && lines[1].ends_with("P00.6   low  LED2 on"));
    assert!(lines[2].starts_with("  0.00300") && lines[2].ends_with("P00.6   high  LED2 off"));
    has(&out, "stopped at 5 ms: time limit");
}

#[test]
fn run_shows_text_frames_and_traps() {
    let out = good(&[
        "run",
        &elf("uart_hello"),
        "--time=9ms",
        "--uart-in=a\\x21@4ms",
    ]);
    has(&out, "uart    \"Hello TriCore\\r\\n\"");
    has(&out, "uart    \"a!\"");
    let bus = [
        "--unplug=USB_UART",
        "--transceiver=P14.0,P14.1",
        "--can-rate=500k,silent",
    ];
    let can = elf("can_pads");
    let args = [&["run", &can, "--time=3ms"][..], &bus].concat();
    has(&good(&args), "can     received 777#1AC0CAC011BA5EBA");
    let out = good(&["run", &elf("traps"), "--time=1ms"]);
    has(&out, "trap class 6 TIN 5 (system call)");
    has(&out, "\ntraps   12\n");
}

#[test]
fn run_writes_json_and_waves() {
    let file = scratch("pwm.vcd", "");
    let args = [
        "run",
        &elf("pwm"),
        "--time=5ms",
        "--json",
        "--pads",
        "--vcd",
        &file,
    ];
    let all: serde_json::Value = serde_json::from_str(&good(&args)).unwrap();
    assert_eq!(all["seconds"], 0.005);
    assert_eq!(all["watched"][0]["pad"], "P00.5");
    assert_eq!(all["watched"][0]["hertz"], 1000.0);
    let pads = all["pads"].as_array().unwrap();
    let pad = pads.iter().find(|p| p["pad"] == "P00.5").unwrap();
    assert_eq!(pad["mode"], "push-pull");
    assert_eq!(pad["timer"], "TOM1_4");
    let waves = std::fs::read_to_string(file).unwrap();
    has(&waves, "$timescale 1 ps $end");
    has(&waves, "P00_5 $end");
}

#[test]
fn pads_explains_the_levels() {
    let out = good(&["pads", &elf("open_drain"), "--time=100us"]);
    let line = out.lines().find(|l| l.starts_with("P02.1")).unwrap();
    assert!(line.contains("open drain") && line.contains("floating"));
    has(&out, "! open drain without a pull-up");
    let short = "--fault=LED1=short:VDD@1ms";
    let out = good(&["pads", &elf("selftest"), "--time=2ms", "--pad=LED1", short]);
    has(&out, "net       contention");
    has(&out, "problem   conflict: P00.5 low, short to VDD");
    let all = good(&["pads", &elf("button"), "--time=1ms", "--all"]);
    assert!(all.lines().count() > 100);
}

#[test]
fn each_kind_of_error_has_its_status() {
    let blinky = elf("blinky");
    assert_eq!(bad(&[]).0, 2);
    assert_eq!(bad(&["fly"]).0, 2);
    assert_eq!(bad(&["run", &blinky, "--board", "X"]).0, 2);
    let (status, text) = bad(&["run", &blinky, "--set", "P99.1=0"]);
    assert_eq!(status, 2);
    has(&text, "P99.1");
    assert_eq!(bad(&["run", "missing.elf"]).0, 3);
    let (status, text) = bad(&["run", &scratch("text.elf", "no program")]);
    assert_eq!(status, 3);
    has(&text, "text.elf");
}

/// A program of one load from the SENT module, which has no model, as an S-record file.
///
/// `movh.a %a2, 0xF000` and `ld.w %d0, [%a2]0x3000`, then a jump to itself.
#[test]
fn a_module_without_a_model_stops_the_run() {
    let record = |kind: &str, body: &[u8]| {
        let sum: u32 = body.iter().map(|b| u32::from(*b)).sum();
        let hex: String = body.iter().map(|b| format!("{b:02X}")).collect();
        format!("S{kind}{hex}{:02X}\n", !sum as u8)
    };
    let missing = good(&["capabilities", "--limits"]);
    has(&missing, "no model, an access stops the run");
    let code = [0x91, 0x00, 0x00, 0x2F, 0x19, 0x20, 0x00, 0x03, 0x3C, 0x00];
    let mut body = vec![4 + 10 + 1, 0x80, 0, 1, 0];
    body.extend(code);
    let text = record("3", &body) + &record("7", &[5, 0x80, 0, 1, 0]);
    let file = scratch("missing.s19", &text);
    let (status, text) = bad(&["run", &file, "--time=1ms"]);
    assert_eq!(status, 4, "{text}");
    has(&text, "SENT");
    let out = good(&["run", &file, "--time=1ms", "--allow-unsupported"]);
    has(&out, "not modeled: ");
}

#[test]
fn scenarios_pass() {
    let mut files: Vec<_> = std::fs::read_dir(root().join("scenarios"))
        .unwrap()
        .map(|f| f.unwrap().path().to_str().unwrap().to_owned())
        .collect();
    files.sort();
    let args: Vec<&str> = ["test"]
        .into_iter()
        .chain(files.iter().map(String::as_str))
        .collect();
    let out = good(&args);
    assert_eq!(out.lines().count(), files.len());
    assert!(files.len() >= 13);
}

#[test]
fn a_scenario_reports_what_is_not_met() {
    let text = format!("firmware = \"{}\"\ntime = \"1ms\"\n", elf("selftest"));
    let led = "[[expect]]\nled = \"LED1\"\nstate = \"off\"\n";
    let traps = "[[expect]]\ntraps = 0\n";
    let file = scratch("wrong.toml", &format!("{text}{led}{traps}"));
    let out = call(&["test", &file]);
    assert_eq!(out.status.code(), Some(1));
    let shown = String::from_utf8(out.stdout).unwrap();
    has(&shown, "1 of 2 met");
    has(&shown, "NOT LED1 at 1 ms is on, expected off");
    assert_eq!(shown.lines().count(), 2);

    let file = scratch("typo.toml", &format!("{text}[[expect]]\nledd = \"LED1\"\n"));
    let (status, text) = bad(&["test", &file]);
    assert_eq!(status, 2);
    has(&text, "ledd");
}

#[test]
fn firmware_files_can_be_read() {
    let out = good(&["disasm", &elf("blinky"), "main"]);
    assert!(out.starts_with("800003ea <main>:\n"), "{out}");
    has(&out, "call 0x80000362 <stm_ticks_per_ms>");
    let (from, to) = ("0x800003ea", "0x800003f2");
    let range = good(&["disasm", &elf("blinky"), &format!("{from}..{to}")]);
    assert_eq!(range.lines().count(), 3);
    assert_eq!(bad(&["disasm", &elf("blinky"), "nothing"]).0, 2);
    has(
        &good(&["inspect", &elf("blinky")]),
        "entry     0xA0000000 <_start>",
    );
}

#[test]
fn the_catalog_lists_boards_and_devices() {
    has(&good(&["boards"]), "KIT_A2G_TC375_LITE");
    has(&good(&["boards", "KIT_A2G_TC375_LITE"]), "P00.5");
    has(&good(&["devices"]), "TC37x");
}
