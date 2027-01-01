//! Values read by hand from the manuals, compared with the generated definitions.

use sim_definition::{
    DefinitionError, Device, Level, MemoryKind, Net, PadKind, Pull, TimSelect, Use, board, boards,
    device, devices,
};

fn tc37x() -> &'static Device {
    device("TC37x").unwrap()
}

fn uses(device: &Device, module: &str, signal: &str) -> Vec<(String, Use)> {
    let pads = device.pads_with(module, signal);
    pads.map(|(pad, how)| (pad.name.clone(), how)).collect()
}

#[test]
fn every_definition_is_valid() {
    for name in devices() {
        assert_eq!(device(name).map(|d| d.name()), Ok(name));
    }
    for name in boards() {
        assert_eq!(board(name).unwrap().name, name);
    }
}

#[test]
fn lists_have_a_fixed_order() {
    let names: Vec<_> = devices().collect();
    assert_eq!(names, ["TC33x", "TC36x", "TC37x", "TC38x", "TC39x"]);
    assert_eq!(boards().count(), 4);
}

/// The sizes of the tables, as counted by the generator. They show a table that got cut off.
#[test]
fn table_sizes() {
    let sizes: Vec<_> = devices()
        .map(|name| device(name).unwrap())
        .map(|d| (d.pads.pad.len(), d.requests.len(), d.silicon.cpu.len()))
        .collect();
    let expected = [
        (132, 295, 1),
        (171, 463, 2),
        (199, 624, 3),
        (334, 791, 4),
        (335, 904, 6),
    ];
    assert_eq!(sizes, expected);
}

/// Reference: TC37x data sheet, pin table of LQFP176, pins 142, 143, 125 and 126.
#[test]
fn uart_and_can_pads() {
    let d = tc37x();
    assert!(uses(d, "ASCLIN0", "TX").contains(&("P14.0".into(), Use::Output(2))));
    assert_eq!(uses(d, "ASCLIN0", "RXA"), [("P14.1".into(), Use::Input)]);
    assert!(uses(d, "CAN0", "TXD00").contains(&("P20.8".into(), Use::Output(5))));
    assert_eq!(uses(d, "CAN0", "RXD00B"), [("P20.7".into(), Use::Input)]);

    let package = d.package("LQFP176").unwrap();
    for (pad, pin) in [
        ("P14.0", "142"),
        ("P14.1", "143"),
        ("P20.7", "125"),
        ("P20.8", "126"),
        ("P00.5", "16"),
    ] {
        assert_eq!(package.pin_of(pad), Some(pin), "{pad}");
    }
}

/// Reference: TC37x data sheet, ball J2 (P00.5).
#[test]
fn everything_about_one_pad() {
    let d = tc37x();
    let pad = d.pad("P00.5").unwrap();
    assert_eq!(pad.kind, PadKind::Gpio);
    assert_eq!(pad.port_pin(), Some((0, 5)));
    assert_eq!(pad.pull, Some(Pull::PU1));
    assert_eq!(pad.domain.as_deref(), Some("VEXT"));
    assert_eq!(pad.buffer.as_deref(), Some("SLOW"));
    let alts: Vec<_> = (1..=3)
        .map(|alt| pad.alt(alt).next().unwrap().to_string())
        .collect();
    assert_eq!(alts, ["GTM.TOUT14", "EDSADC.CGPWMN", "QSPI3.SLSO3"]);
    let inputs: Vec<_> = pad.inputs.iter().map(ToString::to_string).collect();
    assert!(inputs.contains(&"CAN1.RXD11B".into()), "{inputs:?}");
    assert_eq!(pad.analog[0].to_string(), "EVADC.G9CH7");
    // GTM_TIM3_IN4_1, GTM_TIM3_IN0_11 and GTM_TIM2_IN4_1 in the same table.
    let select = |tim, channel, value| TimSelect {
        tim,
        channel,
        value,
    };
    let tims: Vec<_> = d.tims_of(pad).collect();
    let expected = [select(2, 4, 1), select(3, 0, 11), select(3, 4, 1)];
    assert_eq!(tims, expected);
    assert_eq!(d.tout(14).unwrap().pads, ["P00.5"]);
}

#[test]
fn pad_names_have_several_spellings() {
    let d = tc37x();
    for name in ["P0.5", "P00_5", "P0_5", "P00.5"] {
        assert_eq!(d.pad(name).map(|p| p.name.as_str()), Some("P00.5"));
    }
    // AN39 is P40.9 on this device.
    assert_eq!(d.pad("AN39").unwrap().name, "P40.9");
    for name in [
        "", "P", "P.", "P00.", "P0.-5", "P999.1", "PA0", "AN", "AN+1", "P01.0",
    ] {
        assert!(d.pad(name).is_none(), "{name}");
    }
}

/// Reference: TC37x appendix, address map.
#[test]
fn addresses() {
    let d = tc37x();
    let (flash, offset) = d.memory_at(0x8030_0010).unwrap();
    assert_eq!((flash.name.as_str(), offset), ("PF1", 0x10));
    assert_eq!(flash.kind, MemoryKind::Pflash);
    assert_eq!((flash.base, flash.size), (0xA030_0000, 0x0030_0000));
    assert!(d.memory_at(0x8060_0000).is_none());
    let at = |address| d.peripheral_at(address).map(|(p, o)| (p.name.as_str(), o));
    assert_eq!(at(0xF000_0604), Some(("ASCLIN0", 4)));
    assert_eq!(at(0xF000_1010), Some(("STM0", 0x10)));
    assert_eq!(at(0xF003_A004), Some(("P00", 4)));
    assert_eq!(at(0xF003_8300), Some(("SRC", 0x300)));
}

/// Reference: TC3xx appendix, service request register table (STM0 SR0 at 300H), and the
/// Chip ID row of the TC37x addendum.
#[test]
fn requests_and_parts() {
    let d = tc37x();
    assert_eq!(d.request("STM0", "SR0").unwrap().index, 0x300 / 4);
    assert!(d.request("STM0", "SR2").is_none());
    let part = d.variants("TC375TP").next().unwrap();
    assert_eq!(part.chip_id, 0x8900_7580);
    assert_eq!((part.package.as_str(), part.cpus), ("LQFP176", 3));
}

#[test]
fn devices_are_found_by_part() {
    for name in ["tc37x", "TC375", "TC375TP", "tc377tp"] {
        assert_eq!(device(name).map(Device::name), Ok("TC37x"), "{name}");
    }
    for name in ["", "TC", "TC37", "TC379", "TC275", "TC37\u{e9}", "MPC5748G"] {
        let error = device(name).unwrap_err();
        assert!(matches!(error, DefinitionError::Unknown { .. }), "{name}");
    }
    assert_eq!(
        device("TC275").unwrap_err().to_string(),
        "no device `TC275`; known: TC33x, TC36x, TC37x, TC38x, TC39x"
    );
}

/// Reference: TC375 lite Kit V2 manual, sections 2.2 and 4.
#[test]
fn tc375_lite() {
    let b = board("TC375_LK").unwrap();
    let led = &b.led[0];
    assert_eq!((led.name.as_str(), led.active), ("LED1", Some(Level::Low)));
    assert_eq!(led.pad, Net::Pad("P00.5".into()));
    assert_eq!(b.button[0].pad, Net::Pad("P00.7".into()));
    assert_eq!(b.crystal_hz, 20_000_000);
    let net = |name| b.connector_pin(name).map(|p| p.net[0].to_string());
    assert_eq!(net("X2.8").as_deref(), Some("P00.5"));
    assert_eq!(net("D13").as_deref(), Some("P10.2"));
    assert_eq!(net("X303.D13").as_deref(), Some("P10.2"));
    assert_eq!(net("X2.1").as_deref(), Some("GND"));
    // Two Shield2Go connectors have this label.
    assert_eq!(net("MOSI"), None);
    assert_eq!(net("S2G1.MOSI").as_deref(), Some("P20.14"));
    assert_eq!(net("X2.99"), None);
}

#[test]
fn board_aliases_find_the_board() {
    for name in boards() {
        let b = board(name).unwrap();
        for alias in &b.aliases {
            assert_eq!(board(&alias.to_lowercase()).map(|b| &*b.name), Ok(name));
        }
    }
    assert!(board("KIT").is_err());
}
