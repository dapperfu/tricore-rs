//! The AURIX Lite Kits for the board window (aurix-sil) and the web page (docs/wasm): the
//! simulated board, its picture and the list of its IO. Nothing here needs an operating system.
//!
//! Purpose: Keep one source for all boards and for both programs. A board is a [`Kit`], which is
//! data only.
//! Requirements: None
//! Plans: 37@plans/20270101_180222_tc334-lite-kit-sil.md

pub mod chip;
pub mod io;
mod kit;
pub mod picture;

pub use kit::{KITS, Kit, TC334, TC375};

#[cfg(test)]
mod tests {
    use crate::Kit;
    use std::path::{Path, PathBuf};

    /// The folder of the program for a kit.
    pub fn home(kit: &Kit) -> PathBuf {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        root.join(format!("aurix-{}-sil", kit.id.to_lowercase()))
    }

    /// A demo program in it.
    pub fn program(kit: &Kit, name: &str) -> PathBuf {
        home(kit).join("programs").join(name).with_extension("elf")
    }
}
