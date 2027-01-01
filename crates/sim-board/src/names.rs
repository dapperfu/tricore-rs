//! From the names that a user writes to the pads of the device.

use sim_definition::{Board, Device, Net};

/// Purpose: Let a user name a pad as the board does: `P00.5`, `AN0`, `LED1`, `X303.D13` or
/// `CAN.TXD00`.
/// Rationale: Pad names come first, because they are what the other names stand for.
/// Requirements: None
/// Plans: 84@plans/20270101_013114_tricore-emulator-parallel-build.md
pub fn resolve(device: &Device, board: Option<&Board>, name: &str) -> Result<String, String> {
    if let Some(pad) = device.pad(name) {
        return Ok(pad.name.clone());
    }
    let Some(board) = board else {
        return Err(format!("{} has no pad `{name}`", device.name()));
    };
    let nets = parts(board).filter(|(part, _)| part.eq_ignore_ascii_case(name));
    let mut nets: Vec<Net> = nets.map(|(_, net)| net.clone()).collect();
    if let Some(pin) = board.connector_pin(name) {
        nets.extend(pin.net.iter().cloned());
    }
    if let Some(pad) = signal(board, name) {
        nets.push(Net::Pad(pad.to_owned()));
    }
    let pad = nets.iter().find_map(|net| match net {
        Net::Pad(pad) => Some(device.pad(pad)?.name.clone()),
        Net::Other(_) => None,
    });
    match (pad, nets.first()) {
        (Some(pad), _) => Ok(pad),
        (None, Some(net)) => Ok(net.to_string()),
        (None, None) => Err(format!("{} has no pad or part `{name}`", board.name)),
    }
}

/// Buttons, LEDs and potentiometers with their nets.
fn parts(board: &Board) -> impl Iterator<Item = (&str, &Net)> {
    let leds = board.led.iter().map(|l| (l.name.as_str(), &l.pad));
    let buttons = board.button.iter().map(|b| (b.name.as_str(), &b.pad));
    let pots = board.potentiometer.iter();
    leds.chain(buttons)
        .chain(pots.map(|p| (p.name.as_str(), &p.pad)))
}

/// `USB_UART.TX`, `CAN.STB`.
fn signal<'a>(board: &'a Board, name: &str) -> Option<&'a str> {
    let (part, signal) = name.split_once('.')?;
    let component = board.component.iter().find(|c| c.name == part)?;
    let pad = component.signals.get(signal);
    pad.or_else(|| component.control.get(signal))
        .map(String::as_str)
}

/// Everything on the board that hangs on a pad: `LED1`, `USB_UART.TX`, `X2.13`. Parts that are
/// not fitted are left out.
pub fn labels(board: &Board, pad: &str) -> Vec<String> {
    let here = |net: &Net| matches!(net, Net::Pad(name) | Net::Other(name) if name == pad);
    let parts = parts(board).filter(|(_, net)| here(net));
    let mut out: Vec<String> = parts.map(|(name, _)| name.to_owned()).collect();
    for c in board.component.iter().filter(|c| c.fitted) {
        let pins = c.signals.iter().chain(&c.control);
        let pins = pins.filter(|(_, p)| p.as_str() == pad);
        out.extend(pins.map(|(signal, _)| format!("{}.{signal}", c.name)));
    }
    for c in &board.connector {
        let pins = c.pin.iter().filter(|p| p.net.iter().any(here));
        out.extend(pins.map(|p| format!("{}.{}", c.name, p.number)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pad_has_many_names() {
        let board = sim_definition::board("KIT_A2G_TC375_LITE").unwrap();
        let device = sim_definition::device(&board.device).unwrap();
        for (name, pad) in [
            ("P0.5", "P00.5"),
            ("led1", "P00.5"),
            ("BUTTON1", "P00.7"),
            ("POT", "AN0"),
            ("USB_UART.TX", "P14.0"),
            ("CAN.STB", "P20.6"),
            ("X1.3", "P33.11"),
            ("LED3", "ESR0"),
        ] {
            assert_eq!(resolve(device, Some(board), name).unwrap(), pad, "{name}");
        }
        let e = resolve(device, Some(board), "P77.1").unwrap_err();
        assert!(e.contains("KIT_A2G_TC375_LITE") && e.contains("P77.1"));
        assert!(resolve(device, None, "LED1").unwrap_err().contains("TC37x"));
        let labels = labels(board, "P00.5");
        assert_eq!(labels[0], "LED1");
    }
}
