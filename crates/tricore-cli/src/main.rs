//! Command line of the emulator.

mod args;
mod catalog;
mod code;
mod exit;
mod firmware;
mod gdb;
mod live;
mod pads;
mod report;
mod run;
mod scenario;
mod session;
mod test;

use args::{Args, Command};
use exit::{Exit, Outcome, Result, say, usage};
use std::io::{ErrorKind, Write};
use std::process::ExitCode;

type Run = fn(&Args) -> Result<Outcome>;

const COMMANDS: &[(Command, Run)] = &[
    (run::RUN, run::run),
    (test::TEST, test::test),
    (pads::PADS, pads::pads),
    (gdb::GDB, gdb::gdb),
    (code::DISASM, code::disasm),
    (code::INSPECT, code::inspect),
    (catalog::DEVICES, catalog::devices),
    (catalog::BOARDS, catalog::boards),
    (catalog::CAPABILITIES, catalog::capabilities),
];

fn help() -> String {
    let mut out = "Emulator for Infineon AURIX TC3xx microcontrollers.\n\n\
                   Usage: tricore-sim COMMAND [OPTIONS]\n\nCommands:\n"
        .to_owned();
    for (c, _) in COMMANDS {
        out += &format!("  {:<13} {}\n", c.name, c.about);
    }
    out + "\n'tricore-sim COMMAND --help' describes a command. --version prints the version.\n\n"
        + exit::TABLE
}

/// Purpose: Find and run a command.
/// Requirements: None
/// Plans: 85@plans/20270101_013114_tricore-emulator-parallel-build.md
fn execute(mut words: Vec<String>) -> Result<Outcome> {
    if words.is_empty() {
        return Err(usage(format!("no command\n\n{}", help().trim_end())));
    }
    let name = words.remove(0);
    let find = |name: &str| {
        let found = COMMANDS.iter().find(|(c, _)| c.name == name);
        found.ok_or_else(|| {
            usage(format!(
                "unknown command '{name}'. See 'tricore-sim --help'"
            ))
        })
    };
    match name.as_str() {
        "--version" | "-V" | "version" => {
            return Ok(format!("tricore-sim {}\n", env!("CARGO_PKG_VERSION")).into());
        }
        "--help" | "-h" | "help" => {
            return Ok(match words.first() {
                None => help().into(),
                Some(n) => find(n)?.0.help().into(),
            });
        }
        _ => {}
    }
    let (command, run) = find(&name)?;
    let options = words.iter().take_while(|w| *w != "--");
    if options.into_iter().any(|w| w == "--help" || w == "-h") {
        return Ok(command.help().into());
    }
    run(&command.parse(words)?)
}

fn main() -> ExitCode {
    let words = std::env::args_os().skip(1).map(|a| a.into_string());
    let words: std::result::Result<Vec<_>, _> = words.collect();
    let result = match words {
        Ok(w) => execute(w),
        Err(w) => Err(usage(format!("{}: not valid UTF-8", w.display()))),
    };
    let outcome = result.unwrap_or_else(|f| Outcome {
        text: String::new(),
        exit: f.exit,
        note: Some(f.message),
    });
    let mut out = std::io::stdout().lock();
    let written = out
        .write_all(outcome.text.as_bytes())
        .and_then(|()| out.flush());
    if let Some(note) = outcome.note {
        say!("tricore-sim: {note}");
    }
    match written {
        // The reader has seen enough, as in `tricore-sim disasm FILE | head`.
        Err(e) if e.kind() != ErrorKind::BrokenPipe => {
            say!("tricore-sim: standard output: {e}");
            ExitCode::from(Exit::Simulation as u8)
        }
        _ => ExitCode::from(outcome.exit as u8),
    }
}
