//! Assembles `firmware/*.s` and links each to `elf/<name>.elf`.

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::{env, fs};
use tricore_firmware::{TC37X, link};

/// Assembles one file. `--no-reloc` resolves branches inside a section in the assembler.
fn assemble(assembler: &Path, source: &Path, object: &Path) -> Result<Vec<u8>, Box<dyn Error>> {
    let include = source.parent().unwrap_or(Path::new("."));
    let status = Command::new(assembler)
        .args(["-mtc162", "--no-reloc", "-I"])
        .args([include, Path::new("-o"), object, source])
        .status()
        .map_err(|e| format!("cannot run {}: {e}", assembler.display()))?;
    if !status.success() {
        return Err(format!("the assembler failed on {}", source.display()).into());
    }
    let bytes = fs::read(object)?;
    fs::remove_file(object)?;
    Ok(bytes)
}

fn run() -> Result<(), Box<dyn Error>> {
    let assembler = env::var_os("TRICORE_AS")
        .map(PathBuf::from)
        .ok_or("set TRICORE_AS to the path of a TriCore GNU assembler")?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut sources: Vec<PathBuf> = fs::read_dir(root.join("firmware"))?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<_, _>>()?;
    sources.retain(|p| p.extension().is_some_and(|e| e == "s"));
    sources.sort();
    fs::create_dir_all(root.join("elf"))?;
    for source in &sources {
        let output = root
            .join("elf")
            .join(source.file_stem().ok_or("source without a name")?)
            .with_extension("elf");
        let object = assemble(&assembler, source, &output.with_extension("o"))?;
        let linked = link(&object, &TC37X).map_err(|e| format!("{}: {e}", source.display()))?;
        fs::write(&output, &linked)?;
        println!("{} {} bytes", output.display(), linked.len());
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("mkfw: {e}");
            ExitCode::FAILURE
        }
    }
}
