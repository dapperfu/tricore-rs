//! The AURIX Lite Kits for the board window (aurix-sil) and the web page (docs/wasm): the
//! simulated board and its picture. Nothing here needs an operating system.
//!
//! Purpose: Keep one source for all boards and for both programs. A board is a [`Kit`], which is
//! data only.
//! Requirements: None
//! Plans: 37@plans/20270101_180222_tc334-lite-kit-sil.md

pub mod chip;
mod kit;
pub mod picture;

pub use kit::{KITS, Kit, TC334, TC375};

#[cfg(test)]
mod tests {
    use crate::Kit;
    use std::path::{Path, PathBuf};

    /// A demo program of the window of this kit.
    pub fn program(kit: &Kit, name: &str) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let folder = format!("aurix-{}-sil/programs", kit.id.to_lowercase());
        root.join(folder).join(name).with_extension("elf")
    }
}
