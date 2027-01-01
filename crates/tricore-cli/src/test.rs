//! The command that runs scenarios and compares them with their expectations.

use crate::args::{Args, Command, opt};
use crate::exit::{Exit, Failure, Outcome, Result, usage};
use crate::report::{Quiet, Recorder, led_text};
use crate::run::measure;
use crate::scenario::{Expect, Scenario};
use crate::session::{Session, can_node};
use sim_board::quantity::{self, hertz};
use sim_board::{Action, BoardOptions, CAN_NETWORK, CanEntry, CanPads, Level, frame_text};
use sim_kernel::SimTime;
use sim_mcu::Stop;
use std::fmt::Write;
use std::path::Path;

pub const TEST: Command = Command {
    name: "test",
    operands: ("SCENARIO.toml..", 1, usize::MAX),
    about: "Run scenario files and compare the pads, text, frames and variables with them.",
    notes: "A scenario names the firmware, steps in time and expectations. The files in scenarios/\n\
            are examples. Only expectations that are not met are shown, unless --verbose is given.",
    options: &[&[opt(
        "verbose",
        "",
        "Show every expectation with its measured value.",
    )]],
};

/// Result of one comparison: whether it holds, and what was compared.
struct Finding {
    holds: bool,
    text: String,
}

/// Purpose: Check firmware against the levels, signals and values that a file describes.
/// Requirements: None
/// Plans: 85@plans/20270101_013114_tricore-emulator-parallel-build.md
pub fn test(args: &Args) -> Result<Outcome> {
    let verbose = args.flag("verbose");
    let mut text = String::new();
    let mut failed = 0;
    for name in &args.operands {
        let named = |f: Failure| Failure {
            message: format!("{name}: {}", f.message),
            ..f
        };
        let findings = play(Path::new(name)).map_err(named)?;
        let bad = findings.iter().filter(|f| !f.holds).count();
        failed += usize::from(bad > 0);
        let result = if bad > 0 { "FAILED" } else { "ok" };
        let count = findings.len();
        let _ = writeln!(text, "{result:<7} {name}: {} of {count} met", count - bad);
        for f in findings.iter().filter(|f| verbose || !f.holds) {
            let mark = if f.holds { "ok " } else { "NOT" };
            let _ = writeln!(text, "  {mark} {}", f.text);
        }
    }
    Ok(Outcome {
        text,
        exit: if failed > 0 {
            Exit::Failed
        } else {
            Exit::Success
        },
        note: (failed > 0).then(|| format!("{failed} of {} scenarios failed", args.operands.len())),
    })
}

fn play(path: &Path) -> Result<Vec<Finding>> {
    let text = std::fs::read_to_string(path).map_err(usage)?;
    let scenario: Scenario = toml::from_str(&text).map_err(usage)?;
    for (n, expect) in scenario.expect.iter().enumerate() {
        let wrong = |e| usage(format!("expectation {}: {e}", n + 1));
        expect.check().map_err(wrong)?;
    }
    if scenario.expect.is_empty() {
        return Err(usage("no expectations"));
    }
    let mut session = prepare(&scenario, path)?;
    let pads = scenario.expect.iter().filter(|e| e.windowed());
    let pads: Vec<_> = pads.filter_map(|e| e.pad.clone()).collect();
    let recorder = Recorder::new(&mut session.board, &pads, 0, false);
    let mut recorder = recorder.map_err(usage)?;

    let moment = |e: &Expect| e.at.unwrap_or(scenario.time).min(scenario.time);
    let mut order: Vec<usize> = (0..scenario.expect.len()).collect();
    order.sort_by_key(|n| moment(&scenario.expect[*n]));
    let mut findings: Vec<(usize, Finding)> = Vec::new();
    let mut ended = None;
    for n in order {
        let expect = &scenario.expect[n];
        if let Some(at) = expect.at.filter(|at| *at > scenario.time) {
            let at = quantity::time(at);
            return Err(usage(format!(
                "expectation {} is at {at}, after the end",
                n + 1
            )));
        }
        if ended.is_none() {
            let stop = session.run(moment(expect), &mut recorder, &mut Quiet)?;
            ended = (!matches!(stop, Stop::Limit | Stop::Idle)).then_some(stop);
        }
        let found = match &ended {
            // What came after an early end is not known.
            Some(stop) => vec![Finding {
                holds: false,
                text: format!(
                    "expectation {} not reached, stopped at {}: {}",
                    n + 1,
                    quantity::time(session.board.now()),
                    session.reason(stop)
                ),
            }],
            None => look(&session, &recorder, expect, scenario.time).map_err(usage)?,
        };
        findings.extend(found.into_iter().map(|f| (n, f)));
    }
    findings.sort_by_key(|f| f.0);
    Ok(findings.into_iter().map(|f| f.1).collect())
}

fn prepare(scenario: &Scenario, path: &Path) -> Result<Session> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let options = BoardOptions {
        allow_unsupported: scenario.allow_unsupported,
        baud: scenario.baud.unwrap_or(BoardOptions::default().baud),
        terminals: scenario.terminals.clone(),
        transceivers: scenario
            .transceivers
            .iter()
            .map(|(txd, rxd)| CanPads {
                network: CAN_NETWORK.to_owned(),
                txd: txd.clone(),
                rxd: rxd.clone(),
            })
            .collect(),
        unplugged: scenario.unplug.clone(),
        ..BoardOptions::default()
    };
    let mut session = Session::build(
        scenario.board.as_deref(),
        scenario.device.as_deref(),
        options,
        scenario.boot_header,
        &folder.join(&scenario.firmware),
    )?;
    if let Some(text) = &scenario.can {
        let node = can_node(text);
        let node = node.ok_or_else(|| usage(format!("can: `{text}` is no bit rate")))?;
        session.board.join_can(None, node).map_err(usage)?;
    }
    for (a, b) in &scenario.wires {
        let wire = Action::Wire(a.clone(), b.clone(), true);
        session.board.apply(&wire).map_err(usage)?;
    }
    for (n, step) in scenario.step.iter().enumerate() {
        let wrong = |e| usage(format!("step {}: {e}", n + 1));
        let (at, action) = step.action().map_err(wrong)?;
        session.board.schedule(at, action).map_err(wrong)?;
    }
    Ok(session)
}

/// Compares one expectation with the board at this moment.
fn look(
    session: &Session,
    recorder: &Recorder,
    expect: &Expect,
    end: SimTime,
) -> std::result::Result<Vec<Finding>, String> {
    let mut out = Vec::new();
    let board = &session.board;
    let now = quantity::time(board.now());
    let mut compare = |what: String, wanted: String, found: String| {
        let holds = wanted == found;
        let text = if holds {
            format!("{what} is {found}")
        } else {
            format!("{what} is {found}, expected {wanted}")
        };
        out.push(Finding { holds, text });
    };
    if let Some(name) = &expect.pad {
        let pad = board.resolve(name)?;
        let row = board.pad_row(&pad);
        let row = row.ok_or_else(|| format!("{pad} has no pin on this package"))?;
        if let Some(level) = expect.level {
            compare(
                format!("{name} at {now}"),
                level.to_string(),
                row.net.to_string(),
            );
        }
        if let Some(mode) = &expect.mode {
            let found = row.mode.text().to_owned();
            compare(format!("mode of {name} at {now}"), mode.clone(), found);
        }
        if let Some(pull) = &expect.pull {
            let found = row.pull.map_or("none", |up| if up { "up" } else { "down" });
            compare(
                format!("pull of {name} at {now}"),
                pull.clone(),
                found.to_owned(),
            );
        }
        if let Some(function) = &expect.function {
            let found = if row.function.starts_with(function.as_str()) {
                function.clone()
            } else {
                row.function.clone()
            };
            compare(
                format!("function of {name} at {now}"),
                function.clone(),
                found,
            );
        }
    }
    if let (Some(name), Some(state)) = (&expect.led, &expect.state) {
        let leds = board.leds();
        let led = leds.iter().find(|l| l.name.eq_ignore_ascii_case(name));
        let led = led.ok_or_else(|| format!("no LED `{name}`"))?;
        let found = led_text(led.state).to_owned();
        compare(format!("{name} at {now}"), state.clone(), found);
    }
    if let (Some(name), Some(value)) = (&expect.symbol, expect.value) {
        let symbol = session.firmware.symbols.by_name(name);
        let symbol = symbol.ok_or_else(|| format!("the firmware has no symbol `{name}`"))?;
        let size = expect.size.unwrap_or(match symbol.size {
            size @ (1 | 2 | 4) => size,
            _ => 4,
        });
        let mut bytes = [0; 4];
        let part = bytes.get_mut(..size as usize);
        let part = part.ok_or_else(|| format!("{name}: a value has 1, 2 or 4 bytes"))?;
        if !board
            .mcu()
            .peek(expect.core.unwrap_or(0), symbol.address, part)
        {
            return Err(format!("{name}: no memory at 0x{:08X}", symbol.address));
        }
        let number = |v: u32| format!("0x{v:X}");
        let found = number(u32::from_le_bytes(bytes));
        compare(format!("{name} at {now}"), number(value), found);
    }
    if let Some(count) = expect.traps {
        let found = recorder.trap_count.to_string();
        compare(
            format!("number of traps at {now}"),
            count.to_string(),
            found,
        );
    }
    if let Some(text) = &expect.uart {
        let bytes = board.terminal().ok_or("no terminal is connected")?.bytes();
        let holds = bytes
            .windows(text.len().max(1))
            .any(|w| w == text.as_bytes());
        out.push(Finding {
            holds,
            text: format!(
                "uart \"{}\" in \"{}\"",
                text.escape_debug(),
                bytes.escape_ascii()
            ),
        });
    }
    if let Some(frame) = expect.frame()? {
        let log = board.can().ok_or("no CAN bus is connected")?.log();
        let received = log.iter().filter_map(|(_, entry)| match entry {
            CanEntry::Received(f) => Some(*f),
            _ => None,
        });
        let received: Vec<_> = received.collect();
        let all: Vec<_> = received.iter().map(frame_text).collect();
        out.push(Finding {
            holds: received.contains(&frame),
            text: format!("CAN frame {} in [{}]", frame_text(&frame), all.join(" ")),
        });
    }
    if expect.windowed() {
        out.extend(window(session, expect, end)?);
    }
    Ok(out)
}

/// Compares what a recording shows between two moments.
fn window(
    session: &Session,
    expect: &Expect,
    end: SimTime,
) -> std::result::Result<Vec<Finding>, String> {
    let name = expect.pad.as_deref().unwrap_or_default();
    let pad = session.board.resolve(name)?;
    let (from, to) = (expect.from.unwrap_or_default(), expect.to.unwrap_or(end));
    if from >= to || to > session.board.now() {
        return Err(format!("{name}: the window is not inside the run"));
    }
    let trace = session.board.trace();
    if trace.full().is_some_and(|full| full < to) {
        return Err(format!("{name}: too many changes to record"));
    }
    let wave = trace.wave(&pad);
    let wave = wave.ok_or_else(|| format!("{name} is not recorded"))?;
    let tolerance = expect.tolerance.unwrap_or(1.0);
    let span = format!("{} to {}", quantity::time(from), quantity::time(to));
    let mut out = Vec::new();
    let periods = measure(session, &pad, from, to);
    if let Some(wanted) = expect.frequency {
        let found = periods.map(|p| p.hertz());
        let wanted = wanted as f64;
        let off = |f: f64| (f - wanted).abs() * 100.0 / wanted;
        let text = found.map_or("without a whole period".to_owned(), hertz);
        out.push(Finding {
            holds: found.is_some_and(|f| off(f) <= tolerance),
            text: format!("{name} has {text}, expected {}, {span}", hertz(wanted)),
        });
    }
    if let Some(wanted) = expect.duty {
        let found = periods.map(|p| 100.0 * p.duty());
        let text = found.map_or("without a whole period".to_owned(), |d| format!("{d:.2} %"));
        out.push(Finding {
            holds: found.is_some_and(|d| (d - wanted).abs() <= tolerance),
            text: format!("{name} is high for {text}, expected {wanted} %, {span}"),
        });
    }
    if let Some(wanted) = expect.edges {
        let found = wave.edges(from, to).len();
        out.push(Finding {
            holds: found == wanted,
            text: format!("{name} has {found} edges, expected {wanted}, {span}"),
        });
    }
    if expect.steady {
        let levels: Vec<Level> = wave.runs(from, to).iter().map(|r| r.2).collect();
        out.push(Finding {
            holds: levels.len() == 1,
            text: format!(
                "{name} has {} changes, expected none, {span}",
                levels.len() - 1
            ),
        });
    }
    Ok(out)
}
