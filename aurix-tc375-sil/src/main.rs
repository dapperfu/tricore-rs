//! Board window of the AURIX TC375 Lite Kit on the tricore-rs simulator, which runs in this
//! process.
//!
//! Purpose: Show the board with its LEDs, buttons and potentiometer while its firmware runs, next
//! to CAN, XCP and a plot.
//! Rationale: Layout and behaviour are those of devkit-mpc5744p-sil.
//! Requirements: None
//! Plans: 3@plans/20270101_142045_aurix-tc375-sil-gui.md

mod bus;
mod capture;
mod chip;
mod config;
mod dbc;
mod frames;
mod gdb;
mod hostcan;
mod machine;
mod panes;
mod plot;
mod project;
mod record;
mod session;
mod view;
mod xcp;

use config::Config;
use std::path::{Path, PathBuf};
use std::process::Command;

const USAGE: &str = "usage: aurix-tc375-sil [CONFIG.toml | PROGRAM.elf]

Every setting (ELFs, CAN, speed, recording, plot, images, video) is in the
TOML file; see examples/ in the source tree. With no file, the Hello_World
demo runs with the default settings, and so does an ELF alone.";

/// Set on the processes started for the second and further ELFs: which
/// ELF of the config this process runs.
const BOARD_ENV: &str = "AURIX_TC375_SIL_BOARD";

/// An ELF given in place of a config runs with the default settings.
pub fn is_elf(p: &Path) -> bool {
    use std::io::Read;
    let mut m = [0u8; 4];
    std::fs::File::open(p)
        .and_then(|mut f| f.read_exact(&mut m))
        .is_ok()
        && m == *b"\x7fELF"
}

/// The demo program: beside an installed program, else from the source tree.
fn demo_elf() -> PathBuf {
    const DEMO: &str = "programs/Hello_World.elf";
    let installed = || {
        let exe = std::env::current_exe().ok()?;
        let share = exe.parent()?.parent()?.join("share/aurix-tc375-sil");
        Some(share.join(DEMO)).filter(|elf| elf.is_file())
    };
    installed().unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join(DEMO))
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{USAGE}");
        return Ok(());
    }
    if args.len() > 1 || args.iter().any(|a| a.starts_with('-')) {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    let path = args.first().map(PathBuf::from);
    let mut cfg = match &path {
        Some(p) if is_elf(p) => {
            let mut c = Config::default();
            c.sim
                .elf
                .push(std::path::absolute(p).unwrap_or_else(|_| p.clone()));
            c
        }
        Some(p) => Config::load(p).unwrap_or_else(|e| {
            eprintln!("{e}");
            std::process::exit(2);
        }),
        None => Config::default(),
    };
    if cfg.sim.elf.is_empty() {
        cfg.sim.elf.push(demo_elf());
    }
    let n = cfg.sim.elf.len();
    // One board per ELF: each further ELF runs as its own process (own
    // window, own simulation) from the same config, told which ELF is its own.
    let mut children = Vec::new();
    let k = match std::env::var(BOARD_ENV)
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    {
        Some(k) if k < n => k,
        _ => {
            if let (true, Some(p)) = (n > 1, &path) {
                let exe = std::env::current_exe().expect("current exe");
                for k in 1..n {
                    match Command::new(&exe)
                        .arg(p)
                        .env(BOARD_ENV, k.to_string())
                        .spawn()
                    {
                        Ok(c) => children.push(c),
                        Err(e) => eprintln!("{}: {e}", cfg.sim.elf[k].display()),
                    }
                }
            }
            0
        }
    };
    let peers: Vec<PathBuf> = cfg
        .sim
        .elf
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != k)
        .map(|(_, e)| e.clone())
        .collect();
    let cfg = cfg.for_board(k);
    let elf = cfg.sim.elf[0].clone();
    let native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1400.0, 820.0]),
        ..Default::default()
    };
    let title = format!(
        "aurix-tc375-sil: {}",
        elf.file_name().unwrap_or_default().to_string_lossy()
    );
    let result = eframe::run_native(
        &title,
        native,
        Box::new(|cc| Ok(Box::new(view::View::new(cc, cfg, peers)))),
    );
    for mut c in children {
        let _ = c.wait();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A program of this folder.
    pub fn program(name: &str) -> PathBuf {
        let programs = Path::new(env!("CARGO_MANIFEST_DIR")).join("programs");
        programs.join(name).with_extension("elf")
    }

    pub fn free_port() -> u16 {
        let any = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        any.local_addr().unwrap().port()
    }

    #[test]
    fn elf_files() {
        assert!(is_elf(&demo_elf()));
        assert!(!is_elf(Path::new(file!())));
    }
}
