//! Commands that look at a firmware file without running it.

use crate::args::{Args, Command, address};
use crate::exit::{Outcome, Result, usage};
use crate::firmware::{describe, read};
use std::fmt::Write;
use std::path::Path;
use tricore_debug::{BootHeader, Firmware, SymbolKind};

pub const DISASM: Command = Command {
    name: "disasm",
    operands: ("FILE [SYMBOL|START..END]", 1, 2),
    about: "Disassemble a firmware file, one function of it or an address range.",
    notes: "Addresses are hexadecimal with 0x, such as 0x80000020..0x80000040.",
    options: &[],
};

pub const INSPECT: Command = Command {
    name: "inspect",
    operands: ("FILE", 1, 1),
    about: "Show the memory, the entry, the boot mode headers and the symbols of a firmware file.",
    notes: "",
    options: &[],
};

/// The text of an instruction word, or the data if it is none.
pub fn text(word: u32, pc: u32) -> String {
    match tricore_isa::decode(word) {
        Some(insn) => tricore_isa::disassemble(&insn, pc),
        None if tricore_isa::length(word) == 2 => format!(".half 0x{:04x}", word & 0xFFFF),
        None => format!(".word 0x{word:08x}"),
    }
}

/// The parts of a file to disassemble, as start and length.
fn ranges(firmware: &Firmware, wanted: Option<&String>) -> Result<Vec<(u32, u32)>> {
    let Some(wanted) = wanted else {
        let code = firmware.sections.iter();
        let code = code.filter(|s| s.is_code() && s.is_allocated());
        let sections: Vec<_> = code.map(|s| (s.address, s.size)).collect();
        let blocks = firmware.image.blocks().iter();
        return Ok(match sections.is_empty() {
            true => blocks.map(|b| (b.address, b.data.len() as u32)).collect(),
            false => sections,
        });
    };
    if let Some((from, to)) = wanted.split_once("..") {
        let range = address(from)
            .zip(address(to))
            .filter(|(from, to)| from < to);
        let (from, to) = range.ok_or_else(|| usage(format!("`{wanted}` is no address range")))?;
        return Ok(vec![(from, to - from)]);
    }
    let symbol = firmware.symbols.by_name(wanted);
    let symbol = symbol.ok_or_else(|| usage(format!("no symbol `{wanted}`")))?;
    if symbol.size > 0 {
        return Ok(vec![(symbol.address, symbol.size)]);
    }
    // A label without a size reaches to the next one.
    let later = firmware.symbols.all().iter();
    let later = later.filter(|s| !s.absolute && s.address > symbol.address);
    let section = firmware
        .sections
        .iter()
        .find(|s| s.contains(symbol.address));
    let end = section.map(|s| s.address + s.size);
    let next = later.map(|s| s.address).chain(end).min();
    let size = next.map_or(4, |next| next - symbol.address);
    Ok(vec![(symbol.address, size)])
}

pub fn disasm(args: &Args) -> Result<Outcome> {
    let firmware = read(Path::new(&args.operands[0]))?;
    let mut out = String::new();
    for (start, size) in ranges(&firmware, args.operands.get(1))? {
        let end = start.saturating_add(size);
        let mut pc = start;
        let before = out.len();
        while pc < end {
            let Some(low) = firmware.image.bytes(pc, 2) else {
                break;
            };
            if let Some((symbol, 0)) = firmware.symbols.at(pc) {
                let _ = writeln!(out, "\n{pc:08x} <{}>:", symbol.name);
            }
            let mut word = [low[0], low[1], 0, 0];
            let mut len = usize::from(tricore_isa::length(u32::from_le_bytes(word)));
            match firmware.image.bytes(pc, len) {
                Some(bytes) => word[..len].copy_from_slice(bytes),
                None => len = 2,
            }
            let value = u32::from_le_bytes(word);
            let bytes: String = word[..len].iter().map(|b| format!("{b:02x} ")).collect();
            let text = text(value, pc);
            let target = target(&firmware, &text);
            let _ = writeln!(out, "{pc:08x}:  {bytes:<13}{text}{target}");
            pc += len as u32;
        }
        if out.len() == before {
            return Err(usage(format!("the file has nothing at 0x{start:08X}")));
        }
    }
    Ok(out.trim_start_matches('\n').to_owned().into())
}

/// The symbol of an address at the end of an instruction.
fn target(firmware: &Firmware, text: &str) -> String {
    let last = text.rsplit([' ', ',', '\t']).next().unwrap_or("");
    let address = last.strip_prefix("0x").filter(|digits| digits.len() == 8);
    let address = address.and_then(|digits| u32::from_str_radix(digits, 16).ok());
    let symbol = address.and_then(|a| describe(firmware, a));
    symbol.map_or_else(String::new, |s| format!(" <{s}>"))
}

pub fn inspect(args: &Args) -> Result<Outcome> {
    let firmware = read(Path::new(&args.operands[0]))?;
    let mut out = format!("format    {:?}\n", firmware.format);
    if let Some(isa) = firmware.isa() {
        let _ = writeln!(out, "built for {isa}");
    }
    if let Some(entry) = firmware.image.entry {
        let _ = writeln!(
            out,
            "entry     {}",
            crate::firmware::place(&firmware, entry)
        );
    }
    for block in firmware.image.blocks() {
        let size = block.data.len();
        let _ = writeln!(out, "memory    0x{:08X}  {size} bytes", block.address);
        // User configuration blocks start at multiples of 512 bytes.
        for (n, page) in (0u32..).zip(block.data.chunks(0x200)) {
            if let Ok(header) = BootHeader::parse(page) {
                let at = block.address + 0x200 * n;
                let start = header.start;
                let _ = writeln!(out, "boot      header at 0x{at:08X} starts 0x{start:08X}");
            }
        }
    }
    let lines = firmware.lines().map_err(usage)?;
    let sources = lines.files().len();
    let symbols = firmware.symbols.all();
    let _ = writeln!(out, "symbols   {}, source files {sources}", symbols.len());
    for symbol in symbols.iter().filter(|s| s.global && !s.absolute) {
        let kind = match symbol.kind {
            SymbolKind::Function => "function",
            SymbolKind::Object => "object",
            SymbolKind::Label => "label",
        };
        let (address, size) = (symbol.address, symbol.size);
        let _ = writeln!(out, "  0x{address:08X} {size:>7} {kind:<8} {}", symbol.name);
    }
    Ok(out.into())
}
