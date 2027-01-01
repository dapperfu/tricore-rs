//! The command that runs firmware and reports what happens at the pads.

use crate::args::{Args, Command, many, opt};
use crate::exit::{Exit, Outcome, Result, say, simulation, usage};
use crate::live::LIVE;
use crate::pads;
use crate::report::{Printer, Quiet, Recorder, Sink, can_text, led_text, trap_name};
use crate::session::{OUTSIDE, STIMULI, SYNTAX, Session, TARGET};
use serde_json::{Value, json};
use sim_board::quantity::{self, hertz};
use sim_board::{Level, Periods, to_vcd};
use sim_kernel::SimTime;
use sim_mcu::Stop;
use std::fmt::Write;
use std::path::Path;

pub const RUN: Command = Command {
    name: "run",
    operands: ("FILE", 1, 1),
    about: "Run firmware and report pads, LEDs, serial text, CAN frames and traps.",
    notes: SYNTAX,
    options: &[
        TARGET,
        OUTSIDE,
        STIMULI,
        LIVE,
        &[
            many(
                "watch",
                "PAD[,PAD..]",
                "Report changes of these pads. LEDs are always reported.",
            ),
            opt(
                "changes",
                "N",
                "Lines per pad before its changes are only counted. Default: 20.",
            ),
            opt(
                "vcd",
                "FILE",
                "Write the watched pads and LEDs as a value change dump.",
            ),
            opt("pads", "", "Show the pad table at the end."),
            opt("trace", "", "Print every instruction."),
            opt(
                "json",
                "",
                "Print one JSON object at the end instead of text.",
            ),
        ],
    ],
};

const DEFAULT_LINES: u64 = 20;

/// What the recording of a pad says about a stretch of time.
pub fn measure(session: &Session, pad: &str, from: SimTime, to: SimTime) -> Option<Periods> {
    let trace = session.board.trace();
    let complete = trace.full().is_none_or(|full| to <= full);
    trace.wave(pad).filter(|_| complete)?.periods(from, to)
}

/// Purpose: Run firmware for a time and report what it does to its pads.
/// Requirements: None
/// Plans: 85@plans/20270101_013114_tricore-emulator-parallel-build.md
pub fn run(args: &Args) -> Result<Outcome> {
    let path = Path::new(&args.operands[0]);
    let until = Session::time(args)?;
    let mut session = Session::new(args, path)?;
    let mut names: Vec<String> = session.board.leds().into_iter().map(|l| l.net).collect();
    // An LED on a net without a model cannot be watched. The summary says that it is unknown.
    names.retain(|net| session.board.net_state(net).is_some());
    let watched = args.all("watch").flat_map(|w| w.split(','));
    names.extend(watched.map(str::to_owned));
    let limit = args.number("changes")?.unwrap_or(DEFAULT_LINES);
    let limit = usize::try_from(limit).unwrap_or(usize::MAX - 1);
    let trace = args.flag("trace");
    let recorder = Recorder::new(&mut session.board, &names, limit, trace);
    let mut recorder = recorder.map_err(usage)?;
    let json = args.flag("json");
    let stop = {
        let mut sink: Box<dyn Sink> = if json {
            Box::new(Quiet)
        } else {
            Box::new(Printer::new())
        };
        let stop = session.run(until, &mut recorder, sink.as_mut())?;
        recorder.finish(&session, sink.as_mut());
        session.live.finish(&session.board);
        stop
    };
    if let Some(file) = args.get("vcd") {
        let text = to_vcd(session.board.trace(), session.board.now());
        std::fs::write(file, text).map_err(|e| simulation(format!("{file}: {e}")))?;
    }
    if let Some(full) = session.board.trace().full() {
        say!(
            "recording ended at {}: too many changes",
            quantity::time(full)
        );
    }
    let text = if json {
        let mut all = summary_json(&session, &recorder, &stop);
        if args.flag("pads") {
            all["pads"] = pads::json(&session.board.pad_table());
        }
        format!("{all:#}\n")
    } else {
        let mut text = summary(&session, &recorder, &stop);
        if args.flag("pads") {
            let rows = session.board.pad_table();
            text += "\n";
            text += &pads::table(&pads::interesting(rows), false);
        }
        text
    };
    let failure = session.check(&stop);
    Ok(Outcome {
        text,
        exit: failure.as_ref().map_or(Exit::Success, |f| f.exit),
        note: failure.map(|f| f.message),
    })
}

fn changes(level: Level, edges: usize, periods: Option<Periods>) -> String {
    let count = match edges {
        0 => "no change".to_owned(),
        1 => "1 change".to_owned(),
        n => format!("{n} changes"),
    };
    let rate = periods.map_or_else(String::new, |p| {
        format!(", {}, {:.2} % high", hertz(p.hertz()), 100.0 * p.duty())
    });
    format!("{level}, {count}{rate}")
}

fn summary(session: &Session, recorder: &Recorder, stop: &Stop) -> String {
    let board = &session.board;
    let mut out = format!(
        "\nstopped at {}: {}\n",
        quantity::time(board.now()),
        session.reason(stop)
    );
    for core in 0..board.mcu().cores() {
        let count = board.mcu().instructions(core);
        if count > 0 {
            let pc = board.mcu().core(core).map_or(0, |c| c.regs().pc);
            let place = session.place(core, pc);
            let _ = writeln!(out, "CPU{core}    {count} instructions, at {place}");
        }
    }
    if recorder.trap_count > 0 {
        let _ = writeln!(out, "traps   {}", recorder.trap_count);
    }
    for led in board.leds() {
        let _ = writeln!(out, "{:<7} {} ({})", led.name, led_text(led.state), led.net);
    }
    for wave in &board.trace().waves {
        let periods = measure(session, &wave.name, SimTime::ZERO, board.now());
        let text = changes(wave.last(), wave.changes.len(), periods);
        let _ = writeln!(out, "{:<7} {text}", wave.name);
    }
    out += &session.live.summary();
    for (what, count) in board.mcu().unsupported_counts() {
        let _ = writeln!(out, "not modeled: {what} ({count} times)");
    }
    out
}

fn summary_json(session: &Session, recorder: &Recorder, stop: &Stop) -> Value {
    let board = &session.board;
    let now = board.now();
    let seconds = |t: SimTime| t.0 as f64 / 1e12;
    let leds = board.leds().into_iter().map(|l| {
        let state = led_text(l.state);
        json!({"name": l.name, "net": l.net, "state": state})
    });
    let waves = board.trace().waves.iter().map(|w| {
        let periods = measure(session, &w.name, SimTime::ZERO, now);
        json!({
            "pad": w.name,
            "level": w.last().to_string(),
            "changes": w.changes.len(),
            "hertz": periods.map(|p| p.hertz()),
            "duty": periods.map(|p| p.duty()),
        })
    });
    let traps = recorder.traps.iter().map(|t| {
        json!({
            "seconds": seconds(t.time),
            "core": t.core,
            "class": t.class,
            "tin": t.tin,
            "name": trap_name(t.class, t.tin),
            "at": session.place(t.core, t.pc),
        })
    });
    let cores = 0..board.mcu().cores();
    let cores = cores.map(|n| {
        let pc = board.mcu().core(n).map_or(0, |c| c.regs().pc);
        json!({"instructions": board.mcu().instructions(n), "pc": session.place(n, pc)})
    });
    let uart = board.terminal().map(|t| {
        let bytes = t.bytes();
        String::from_utf8_lossy(&bytes).into_owned()
    });
    let can = board.can_networks().into_iter().flat_map(|name| {
        let log = board.can_network(name).map_or(&[][..], |bus| bus.log());
        let line = move |(t, e): &(SimTime, _)| {
            json!({"network": name, "seconds": seconds(*t), "event": can_text(e)})
        };
        log.iter().map(line)
    });
    let resets = recorder.resets.iter();
    let resets = resets.map(|(t, why)| json!({"seconds": seconds(*t), "reason": why}));
    json!({
        "board": board.definition().map(|b| &b.name),
        "device": board.device().name(),
        "seconds": seconds(now),
        "stop": session.reason(stop),
        "cores": cores.collect::<Vec<_>>(),
        "leds": leds.collect::<Vec<_>>(),
        "watched": waves.collect::<Vec<_>>(),
        "uart": uart,
        "can": can.collect::<Vec<_>>(),
        "live": session.live.json(),
        "reproducible": !session.live.is_live(),
        "traps": traps.collect::<Vec<_>>(),
        "trap_count": recorder.trap_count,
        "resets": resets.collect::<Vec<_>>(),
        "not_modeled": board.mcu().unsupported_counts(),
    })
}
