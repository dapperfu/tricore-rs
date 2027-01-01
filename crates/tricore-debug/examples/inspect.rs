//! Prints what the loader finds in a firmware file: `inspect <file>`.

use tricore_debug::{BootHeader, Firmware};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::args_os().nth(1).ok_or("usage: inspect <file>")?;
    let f = Firmware::parse(&std::fs::read(path)?)?;
    println!("{:?}, entry {:08X?}", f.format, f.image.entry);
    if let Some(isa) = f.isa() {
        println!("built for {isa}");
    }
    for b in f.image.blocks() {
        println!("block 0x{:08X}, {} bytes", b.address, b.data.len());
        // User configuration blocks start at multiples of 512 bytes.
        for (i, page) in b.data.chunks(0x200).enumerate() {
            if let Ok(h) = BootHeader::parse(page) {
                let at = b.address as usize + 0x200 * i;
                println!("  boot header at 0x{at:08X}: {h:08X?}");
            }
        }
    }
    let lines = f.lines()?;
    println!(
        "{} symbols, {} source files",
        f.symbols.all().len(),
        lines.files().len()
    );
    for note in f.notes.iter().chain(&lines.notes) {
        println!("note: {note}");
    }
    Ok(())
}
