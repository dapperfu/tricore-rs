//! Commands that list what this build knows.

use crate::args::{Args, Command, opt};
use crate::exit::{Outcome, Result, usage};
use sim_board::{Board, BoardOptions};
use sim_periph::CapabilityStatus;
use std::fmt::Write;

pub const DEVICES: Command = Command {
    name: "devices",
    operands: ("", 0, 0),
    about: "List the devices and their packages.",
    notes: "",
    options: &[],
};

pub const BOARDS: Command = Command {
    name: "boards",
    operands: ("[BOARD]", 0, 1),
    about: "List the boards, or what is on one of them.",
    notes: "",
    options: &[],
};

pub const CAPABILITIES: Command = Command {
    name: "capabilities",
    operands: ("", 0, 0),
    about: "List what is modeled, and what is not.",
    notes: "",
    options: &[&[
        opt("device", "D", "Device. Default: TC37x."),
        opt("limits", "", "Leave out what is fully modeled."),
    ]],
};

pub fn devices(_args: &Args) -> Result<Outcome> {
    let mut out = String::new();
    for name in sim_definition::devices() {
        let device = sim_definition::device(name).map_err(usage)?;
        let silicon = &device.silicon;
        let packages = device.packages.iter().map(|p| p.package.as_str());
        let packages: Vec<_> = packages.collect();
        // A device without models has a definition only.
        let state = match Board::bare(name, BoardOptions::default()) {
            Ok(_) => "",
            Err(_) => "  (definition only, cannot run)",
        };
        let _ = writeln!(
            out,
            "{name:<6} {} CPUs, {} MHz, {}{state}",
            silicon.cpu.len(),
            silicon.max_cpu_hz / 1_000_000,
            packages.join(" "),
        );
    }
    Ok(out.into())
}

pub fn boards(args: &Args) -> Result<Outcome> {
    let mut out = String::new();
    if let Some(name) = args.operands.first() {
        return board(name);
    }
    for name in sim_definition::boards() {
        let board = sim_definition::board(name).map_err(usage)?;
        let part = board.variant.as_deref().unwrap_or(&board.device);
        let _ = writeln!(out, "{name:<20} {part} {}", board.package);
    }
    Ok(out.into())
}

fn board(name: &str) -> Result<Outcome> {
    let board = sim_definition::board(name).map_err(usage)?;
    let mut out = format!("{} with {} {}\n", board.name, board.device, board.package);
    let mut line = |kind: &str, name: &str, text: String| {
        let _ = writeln!(out, "{kind:<14} {name:<16} {text}");
    };
    for led in &board.led {
        let color = led.color.as_deref().unwrap_or("");
        line("LED", &led.name, format!("{} {color}", led.pad));
    }
    for button in &board.button {
        line("button", &button.name, button.pad.to_string());
    }
    for pot in &board.potentiometer {
        line("potentiometer", &pot.name, pot.pad.to_string());
    }
    for c in &board.component {
        let pins = c.signals.iter().chain(&c.control);
        let pins: Vec<_> = pins
            .map(|(signal, pad)| format!("{signal}={pad}"))
            .collect();
        let fitted = if c.fitted { "" } else { " (not fitted)" };
        line(&c.kind, &c.name, format!("{}{fitted}", pins.join(" ")));
    }
    for c in &board.connector {
        line("connector", &c.name, format!("{} pins", c.pin.len()));
    }
    for fact in &board.missing {
        line("not known", "", fact.clone());
    }
    let lines: Vec<_> = out.lines().map(str::trim_end).collect();
    Ok((lines.join("\n") + "\n").into())
}

pub fn capabilities(args: &Args) -> Result<Outcome> {
    let name = args.get("device").unwrap_or("TC37x");
    let board = Board::bare(name, BoardOptions::default()).map_err(usage)?;
    let mut out = String::new();
    for (module, c) in board.mcu().capabilities() {
        let status = match c.status {
            CapabilityStatus::Modeled if args.flag("limits") => continue,
            CapabilityStatus::Modeled => "modeled",
            CapabilityStatus::Partial => "partial",
            CapabilityStatus::Unsupported => "unsupported",
            CapabilityStatus::NotApplicable => "n/a",
        };
        let _ = writeln!(out, "{module:<10} {status:<12} {}: {}", c.feature, c.note);
    }
    Ok(out.into())
}
