//! Board window of the AURIX TC375 Lite Kit on the tricore-rs simulator. Everything else is in
//! aurix-sil.
//!
//! Requirements: None
//! Plans: 37@plans/20270101_180222_tc334-lite-kit-sil.md

use std::path::Path;

fn main() -> eframe::Result {
    aurix_sil::run(aurix_sil::App {
        name: env!("CARGO_PKG_NAME"),
        home: Path::new(env!("CARGO_MANIFEST_DIR")),
        kit: &aurix_kit::TC375,
    })
}
