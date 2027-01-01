//! The command that shows the pads, and the table of it.

use crate::args::{Args, Command, many, opt};
use crate::exit::{Exit, Outcome, Result, usage};
use crate::live::LIVE;
use crate::report::{Quiet, Recorder};
use crate::session::{OUTSIDE, STIMULI, Session, TARGET};
use serde_json::{Value, json};
use sim_board::quantity::{self, volts};
use sim_board::{Level, PadRow};
use sim_nets::Logic;
use std::path::Path;

pub const PADS: Command = Command {
    name: "pads",
    operands: ("FILE", 1, 1),
    about: "Run firmware for a time and show how every pad is configured and driven.",
    notes: "Without --all or --pad, pads are left out that the firmware did not configure and that\n\
            nothing on the board drives.\n\n\
            MODE    direction, and the pull inside the pad\n\
            FUNCTION  the signal behind the output multiplexer\n\
            CHIP    what the pad puts on the net\n\
            NET     the level that results from all drivers\n\
            READS   what the input buffer shows to the chip\n\
            FROM    other drivers that decide the level\n\
            BOARD   what is connected on the board\n",
    options: &[
        TARGET,
        OUTSIDE,
        STIMULI,
        LIVE,
        &[
            opt("all", "", "Show all pads of the package."),
            many("pad", "PAD[,PAD..]", "Show these pads in detail."),
            opt("json", "", "Print JSON."),
        ],
    ],
};

/// Names of connector pins are only shown in detail: most pads have one.
fn parts(row: &PadRow) -> impl Iterator<Item = &String> {
    let connector = |label: &str| {
        let pin = label.rsplit_once('.').map(|(_, pin)| pin);
        pin.is_some_and(|p| p.bytes().all(|b| b.is_ascii_digit()))
    };
    row.labels.iter().filter(move |l| !connector(l))
}

/// The pads that the firmware configured, or whose level comes from the board.
pub fn interesting(rows: Vec<PadRow>) -> Vec<PadRow> {
    let used = |r: &PadRow| r.configured || !r.from.is_empty() || !r.problems.is_empty();
    rows.into_iter().filter(used).collect()
}

/// Purpose: Show why each pad has its level, in one line per pad.
/// Requirements: None
/// Plans: 85@plans/20270101_013114_tricore-emulator-parallel-build.md
pub fn pads(args: &Args) -> Result<Outcome> {
    let until = Session::time(args)?;
    let mut session = Session::new(args, Path::new(&args.operands[0]))?;
    let recorder = Recorder::new(&mut session.board, &[], 0, false);
    let mut recorder = recorder.map_err(usage)?;
    let mut rows = Vec::new();
    for name in args.all("pad").flat_map(|p| p.split(',')) {
        let pad = session.board.resolve(name).map_err(usage)?;
        rows.push(pad);
    }
    let stop = session.run(until, &mut recorder, &mut Quiet)?;
    session.live.finish(&session.board);
    let detail = !rows.is_empty();
    let rows = if detail {
        let row = |pad: &String| {
            let row = session.board.pad_row(pad);
            row.ok_or_else(|| usage(format!("{pad} has no pin on this package")))
        };
        rows.iter().map(row).collect::<Result<Vec<_>>>()?
    } else if args.flag("all") {
        session.board.pad_table()
    } else {
        interesting(session.board.pad_table())
    };
    let text = if args.flag("json") {
        format!("{:#}\n", json(&rows))
    } else if detail {
        rows.iter().map(details).collect::<Vec<_>>().join("\n")
    } else {
        let now = quantity::time(session.board.now());
        format!("{}\n{} pads at {now}\n", table(&rows, true), rows.len())
    };
    let failure = session.check(&stop);
    Ok(Outcome {
        text,
        exit: failure.as_ref().map_or(Exit::Success, |f| f.exit),
        note: failure.map(|f| f.message),
    })
}

fn mode(row: &PadRow) -> String {
    let pull = match row.pull {
        Some(true) => ", pull-up",
        Some(false) => ", pull-down",
        None => "",
    };
    format!("{}{pull}", row.mode.text())
}

fn function(row: &PadRow) -> String {
    match &row.timer {
        Some(timer) => format!("{} = {timer}", row.function),
        None => row.function.clone(),
    }
}

fn reads(row: &PadRow) -> String {
    match (row.microvolts, row.reads) {
        (Some(uv), _) if matches!(row.net, Level::Analog(_)) => volts(uv),
        (_, Logic::Low) => "0".to_owned(),
        (_, Logic::High) => "1".to_owned(),
        (_, Logic::HighZ | Logic::Unknown) => "?".to_owned(),
    }
}

/// Lines with aligned columns. Problems follow under their pad.
pub fn table(rows: &[PadRow], pins: bool) -> String {
    let mut lines = vec![(
        [
            "PAD", "PIN", "MODE", "FUNCTION", "CHIP", "NET", "READS", "FROM", "BOARD",
        ]
        .map(str::to_owned),
        Vec::new(),
    )];
    for row in rows {
        let board: Vec<_> = parts(row).map(String::as_str).collect();
        let cells = [
            row.pad.clone(),
            row.pin.clone().unwrap_or_default(),
            mode(row),
            function(row),
            row.drives.clone(),
            row.net.to_string(),
            reads(row),
            row.from.join(", "),
            board.join(", "),
        ];
        lines.push((cells, row.problems.clone()));
    }
    // A column without content only takes space.
    let widths: Vec<usize> = (0..9)
        .map(|n| {
            let cells = lines.iter().skip(1).map(|l| l.0[n].chars().count());
            match cells.max().unwrap_or(0) {
                0 => 0,
                _ if n == 1 && !pins => 0,
                width => width.max(lines[0].0[n].len()),
            }
        })
        .collect();
    let mut out = String::new();
    for (cells, problems) in &lines {
        let mut line = String::new();
        for (cell, width) in cells.iter().zip(&widths).filter(|(_, w)| **w > 0) {
            line += &format!("{cell:<width$}  ");
        }
        out += line.trim_end();
        out.push('\n');
        for problem in problems {
            out += &format!("        ! {problem}\n");
        }
    }
    out
}

/// Everything about one pad, one fact per line.
pub fn details(row: &PadRow) -> String {
    let list = |v: &[String]| v.join(", ");
    let facts = [
        ("pin", row.pin.clone().unwrap_or_default()),
        ("mode", mode(row)),
        ("function", function(row)),
        ("driver", row.strength.unwrap_or_default().to_owned()),
        ("chip", row.drives.clone()),
        ("net", row.net.to_string()),
        ("reads", reads(row)),
        ("from", list(&row.from)),
        ("board", list(&row.labels)),
        ("feeds", list(&row.inputs)),
        ("problem", list(&row.problems)),
    ];
    let mut out = format!("{}\n", row.pad);
    for (name, value) in facts.iter().filter(|f| !f.1.is_empty()) {
        out += &format!("  {name:<9} {value}\n");
    }
    out
}

pub fn json(rows: &[PadRow]) -> Value {
    let reads = |r: &PadRow| r.reads.known().map(u8::from);
    let pull = |r: &PadRow| r.pull.map(|up| if up { "up" } else { "down" });
    let row = |r: &PadRow| {
        json!({
            "pad": r.pad,
            "pin": r.pin,
            "mode": r.mode.text(),
            "pull": pull(r),
            "function": r.function,
            "timer": r.timer,
            "driver": r.strength,
            "chip": r.drives,
            "net": r.net.to_string(),
            "reads": reads(r),
            "microvolts": r.microvolts,
            "from": r.from,
            "problems": r.problems,
            "board": r.labels,
            "feeds": r.inputs,
            "configured": r.configured,
        })
    };
    rows.iter().map(row).collect()
}
