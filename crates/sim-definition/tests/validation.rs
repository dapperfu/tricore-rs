//! Damaged definitions are refused, and the message names the place.

use proptest::prelude::*;
use sim_definition::{Board, DefinitionError, Device, DeviceTexts, Text};

const DEVICE: &str = include_str!("../../../definitions/devices/tc33x.toml");
const REQUESTS: &str = include_str!("../../../definitions/devices/tc33x-requests.toml");
const PADS: &str = include_str!("../../../definitions/devices/tc33x-pads.toml");
const PACKAGES: [&str; 5] = [
    include_str!("../../../definitions/packages/tc33x-tqfp80.toml"),
    include_str!("../../../definitions/packages/tc33x-tqfp100.toml"),
    include_str!("../../../definitions/packages/tc33x-tqfp144.toml"),
    include_str!("../../../definitions/packages/tc33x-lfbga180.toml"),
    include_str!("../../../definitions/packages/tc33x-lfbga292.toml"),
];
const BOARD: &str = include_str!("../../../definitions/boards/kit-a2g-tc334-lite.toml");

#[derive(Clone, Copy)]
enum File {
    Device,
    Requests,
    Pads,
    Package,
}

fn load(file: File, text: &str) -> Result<Device, DefinitionError> {
    let choose = |this: bool, good| if this { text } else { good };
    let mut packages = PACKAGES.map(|text| Text {
        file: "package",
        text,
    });
    if matches!(file, File::Package) {
        packages[0].text = text;
    }
    Device::load(DeviceTexts {
        device: Text {
            file: "device",
            text: choose(matches!(file, File::Device), DEVICE),
        },
        requests: Text {
            file: "requests",
            text: choose(matches!(file, File::Requests), REQUESTS),
        },
        pads: Text {
            file: "pads",
            text: choose(matches!(file, File::Pads), PADS),
        },
        packages: &packages,
    })
}

fn replace(text: &str, from: &str, to: &str) -> String {
    assert!(text.contains(from), "the definition no longer has `{from}`");
    text.replacen(from, to, 1)
}

/// The problems after the first `from` of a file became `to`.
#[track_caller]
fn expect(file: File, from: &str, to: &str, problem: &str) {
    let text = match file {
        File::Device => DEVICE,
        File::Requests => REQUESTS,
        File::Pads => PADS,
        File::Package => PACKAGES[0],
    };
    let error = load(file, &replace(text, from, to))
        .unwrap_err()
        .to_string();
    assert!(error.lines().any(|l| l == problem), "got:\n{error}");
}

#[track_caller]
fn expect_board(from: &str, to: &str, problem: &str) {
    let text = replace(BOARD, from, to);
    let source = Text {
        file: "board",
        text: &text,
    };
    let error = Board::load(source).unwrap_err().to_string();
    assert!(error.lines().any(|l| l == problem), "got:\n{error}");
}

#[test]
fn undamaged_files_load() {
    assert!(load(File::Device, DEVICE).is_ok());
}

#[test]
fn duplicate_pad() {
    expect(
        File::Pads,
        r#"name = "P00.1""#,
        r#"name = "P00.0""#,
        "pads: pad P00.0: is listed twice",
    );
}

#[test]
fn two_modules_on_one_alternate_output() {
    expect(
        File::Pads,
        r#""2:ASCLIN0.TX""#,
        r#""2:ASCLIN0.TX", "2:QSPI0.MTSR""#,
        "pads: pad P14.0: ALT2 has ASCLIN0.TX and QSPI0.MTSR",
    );
}

#[test]
fn unknown_module() {
    expect(
        File::Pads,
        r#""2:ASCLIN0.TX""#,
        r#""2:ASCLIN99.TX""#,
        "pads: pad P14.0: ASCLIN99.TX names an unknown module",
    );
    expect(
        File::Requests,
        r#"module = "STM0""#,
        r#"module = "STM7""#,
        "requests: request SRC_STM0SR0: names unknown module STM7",
    );
}

#[test]
fn pad_outside_its_port() {
    expect(
        File::Pads,
        r#"name = "P00.1""#,
        r#"name = "P00.15""#,
        "pads: pad P00.15: is no pin of its port",
    );
}

#[test]
fn overlapping_ranges() {
    // STM0 is at F0001000. A memory overlaps through its cached view, too.
    expect(
        File::Device,
        "base = 0xF0000600",
        "base = 0xF0001000",
        "device: peripheral STM0: overlaps ASCLIN0 at 0xF0001000",
    );
    expect(
        File::Device,
        "cached = 0x90000000",
        "cached = 0x80000000",
        "device: memory PF0: overlaps CPU0_DLMU at 0x80000000",
    );
}

#[test]
fn bad_range() {
    expect(
        File::Device,
        "base = 0xF0000600, size = 0x00000100",
        "base = 0xFFFFFF80, size = 0x00000100",
        "device: peripheral ASCLIN0: ends past the address space",
    );
}

#[test]
fn request_index_twice() {
    expect(
        File::Requests,
        "index = 193",
        "index = 192",
        "requests: request SRC_STM0SR1: has index 192 like SRC_STM0SR0",
    );
}

#[test]
fn gtm_tables_match_the_pads() {
    expect(
        File::Pads,
        r#"{ number = 14, pads = ["P00.5"]"#,
        r#"{ number = 14, pads = ["P00.6"]"#,
        "pads: pad P00.5: GTM.TOUT14 is not in tout",
    );
    expect(
        File::Pads,
        r#""TOM0_12""#,
        r#""TOM0-12""#,
        "pads: tout 4: source TOM0-12 is no timer channel",
    );
}

#[test]
fn package_names_an_unknown_pad() {
    expect(
        File::Package,
        r#""AN4""#,
        r#""AN99""#,
        "package: pad AN99: is no pad of the device",
    );
}

#[test]
fn syntax_errors_name_the_line() {
    let error = load(File::Device, "schema = 1\nname = TC33x\n").unwrap_err();
    assert!(error.to_string().starts_with("device: line 2: "), "{error}");
    let error = load(
        File::Pads,
        &replace(PADS, r#""2:ASCLIN0.TX""#, r#""9:ASCLIN0.TX""#),
    );
    let error = error.unwrap_err().to_string();
    assert!(error.contains("the alternate output is 0 to 7"), "{error}");
    let error = load(File::Device, &replace(DEVICE, "lockstep =", "lockstop ="));
    let error = error.unwrap_err().to_string();
    assert!(error.contains("unknown field `lockstop`"), "{error}");
}

#[test]
fn other_schema() {
    expect(
        File::Device,
        "schema = 1",
        "schema = 2",
        "device: schema: is 2, this version reads 1",
    );
}

#[test]
fn board_wiring() {
    expect_board(
        r#"pad = "P00.5""#,
        r#"pad = "P00.10""#,
        "board: led LED1: P00.10 is not bonded in TQFP144",
    );
    expect_board(
        r#"pad = "P00.5""#,
        r#"pad = "P00.15""#,
        "board: led LED1: P00.15 is no pad of the device",
    );
    expect_board(
        r#"TX = "P14.0""#,
        r#"TX = "P14.3""#,
        "board: component USB_UART: P14.3 does not carry ASCLIN0.TX",
    );
    expect_board(
        "number = 2, net = [\"3V3\"]",
        "number = 1, net = [\"3V3\"]",
        "board: connector X1.1: is listed twice",
    );
    expect_board(
        r#"package = "TQFP144""#,
        r#"package = "TQFP100""#,
        "board: variant: TC334LP does not exist in TQFP100",
    );
}

#[test]
fn board_with_an_unknown_net() {
    let text = replace(BOARD, r#"net = ["3V3"]"#, r#"net = ["P5.99.1"]"#);
    let source = Text {
        file: "board",
        text: &text,
    };
    let error = Board::load(source).unwrap_err().to_string();
    assert!(
        error.contains("`P5.99.1` is neither a pad nor a known net"),
        "{error}"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Any damage gives an error or a device, never a panic.
    #[test]
    fn damage_never_panics(at in 0..DEVICE.len() - 4, with in "[0-9A-Fx\"{}=,. \n-]{1,4}") {
        let mut text = DEVICE.as_bytes().to_vec();
        text.splice(at..at + with.len(), with.bytes());
        if let Ok(text) = String::from_utf8(text) {
            let _ = load(File::Device, &text);
        }
    }

    #[test]
    fn pad_lookup_never_panics(name in "(P|AN)?[0-9]{0,4}[._]?\\PC{0,3}") {
        let _ = sim_definition::device("TC33x").unwrap().pad(&name);
        let _ = sim_definition::device(&name);
    }
}
