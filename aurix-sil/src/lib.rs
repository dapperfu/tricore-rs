//! Board window of an AURIX Lite Kit on the tricore-rs simulator, which runs in this process. Each
//! kit has a program of its own, which calls [`run`].
//!
//! Purpose: Show the board with its LEDs, buttons and potentiometer while its firmware runs, next
//! to CAN, XCP and a plot.
//! Rationale: Layout and behaviour are those of devkit-mpc5744p-sil.
//! Requirements: None
//! Plans: 3@plans/20270101_142045_aurix-tc375-sil-gui.md
//! Plans: 37@plans/20270101_180222_tc334-lite-kit-sil.md

mod bus;
mod capture;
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

use aurix_kit::Kit;
use config::Config;
use std::path::{Path, PathBuf};
use std::process::Command;

/// A program with this window: what differs from one board to the other.
#[derive(Clone, Copy)]
pub struct App {
    pub name: &'static str,
    /// Its folder in the source tree, with `programs` and `examples`.
    pub home: &'static Path,
    pub kit: &'static Kit,
}

fn usage(name: &str) -> String {
    format!(
        "usage: {name} [CONFIG.toml | PROGRAM.elf]

Every setting (ELFs, CAN, speed, recording, plot, images, video) is in the
TOML file; see examples/ in the source tree. With no file, the Hello_World
demo runs with the default settings, and so does an ELF alone."
    )
}

/// Set on the processes started for the second and further ELFs: which
/// ELF of the config this process runs.
const BOARD_ENV: &str = "AURIX_SIL_BOARD";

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
fn demo_elf(app: App) -> PathBuf {
    const DEMO: &str = "programs/Hello_World.elf";
    let installed = || {
        let exe = std::env::current_exe().ok()?;
        let share = exe.parent()?.parent()?.join("share").join(app.name);
        Some(share.join(DEMO)).filter(|elf| elf.is_file())
    };
    installed().unwrap_or_else(|| app.home.join(DEMO))
}

/// The whole program: reads the command line and opens the window.
pub fn run(app: App) -> eframe::Result {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{}", usage(app.name));
        return Ok(());
    }
    if args.len() > 1 || args.iter().any(|a| a.starts_with('-')) {
        eprintln!("{}", usage(app.name));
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
        cfg.sim.elf.push(demo_elf(app));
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
        "{}: {}",
        app.name,
        elf.file_name().unwrap_or_default().to_string_lossy()
    );
    let result = eframe::run_native(
        &title,
        native,
        Box::new(|cc| Ok(Box::new(view::View::new(cc, app.kit, cfg, peers)))),
    );
    for mut c in children {
        let _ = c.wait();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kit of the tests, and its programs. aurix-kit tests what depends on the kit.
    pub const KIT: &Kit = &aurix_kit::TC375;

    /// The folder of the program for a kit.
    pub fn home(kit: &Kit) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        root.join(format!("aurix-{}-sil", kit.id.to_lowercase()))
    }

    pub fn program(name: &str) -> PathBuf {
        home(KIT).join("programs").join(name).with_extension("elf")
    }

    pub fn free_port() -> u16 {
        let any = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        any.local_addr().unwrap().port()
    }

    #[test]
    fn elf_files() {
        let app = App {
            name: "test",
            home: Box::leak(home(KIT).into_boxed_path()),
            kit: KIT,
        };
        assert!(is_elf(&demo_elf(app)));
        assert!(!is_elf(Path::new(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/lib.rs"
        ))));
    }
}
