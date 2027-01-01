//! Links one relocatable object to an executable.

use crate::elf::{self, Elf, Section};
use crate::error::LinkError;
use crate::layout::{Layout, Rule};
use crate::reloc::{self, Lookup};
use crate::write::{self, Image, OutSection, OutSymbol};

/// Smallest section alignment, so that every segment starts on a word.
const MIN_ALIGN: u32 = 4;

/// An input section with its final addresses.
struct Placed<'a> {
    input: usize,
    section: &'a Section<'a>,
    run: u32,
    load: u32,
}

/// Purpose: turn the assembler's output into the ELF file that one would flash.
/// Assumptions: the object was assembled with `--no-reloc`, so that branches inside a section
/// are already resolved.
/// Requirements: None
/// Plans: 83@plans/20270101_013114_tricore-emulator-parallel-build.md
/// Reference: TriCore EABI v2.3, chapter 4
pub fn link(object: &[u8], layout: &Layout) -> Result<Vec<u8>, LinkError> {
    let object = Elf::parse(object)?;
    if object.kind != elf::ET_REL {
        return Err(LinkError::Malformed("not a relocatable object"));
    }
    let (placed, provided) = place(&object, layout)?;
    let symbols = resolve(&object, &placed, &provided)?;
    let sections = placed
        .iter()
        .map(|p| relocate(&object, p, &symbols))
        .collect::<Result<Vec<_>, _>>()?;
    let entry = symbols
        .iter()
        .find(|s| s.name == layout.entry && s.defined)
        .ok_or_else(|| LinkError::Undefined(layout.entry.into()))?
        .value;
    write::executable(&Image {
        flags: object.flags,
        entry,
        sections,
        symbols,
    })
}

fn matches(rule: &Rule, name: &str) -> bool {
    name.strip_prefix(rule.section)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

type Provided = Vec<(String, u32)>;

/// Gives each allocated section an address, and defines the symbols of the layout.
fn place<'a>(
    object: &'a Elf<'a>,
    layout: &Layout,
) -> Result<(Vec<Placed<'a>>, Provided), LinkError> {
    let wanted = |s: &Section<'_>| s.flags & elf::SHF_ALLOC != 0 && s.size != 0;
    for section in object.sections.iter().filter(|s| wanted(s)) {
        if !layout.rules.iter().any(|r| matches(r, section.name)) {
            return Err(LinkError::NoRule(section.name.into()));
        }
    }
    let mut next: Vec<u32> = layout.regions.iter().map(|r| r.base).collect();
    let mut reserve = |region: usize, section: &Section<'_>| {
        let r = &layout.regions[region];
        let full = || LinkError::RegionFull {
            region: r.name,
            section: section.name.into(),
        };
        let align = section.align.max(MIN_ALIGN);
        let base = next[region]
            .checked_next_multiple_of(align)
            .ok_or_else(full)?;
        let end = base.checked_add(section.size).ok_or_else(full)?;
        if end - r.base > r.size {
            return Err(full());
        }
        next[region] = end;
        Ok(base)
    };
    let mut placed: Vec<Placed<'a>> = Vec::new();
    let mut provided: Provided = layout
        .symbols
        .iter()
        .map(|&(name, value)| (name.into(), value))
        .collect();
    for rule in layout.rules {
        let first = placed.len();
        let members = object.sections.iter().enumerate();
        for (input, section) in members.filter(|(_, s)| wanted(s) && matches(rule, s.name)) {
            let run = reserve(rule.run, section)?;
            let load = match rule.load {
                Some(region) if section.kind != elf::SHT_NOBITS => reserve(region, section)?,
                _ => run,
            };
            placed.push(Placed {
                input,
                section,
                run,
                load,
            });
        }
        if let Some(prefix) = rule.symbols {
            let base = layout.regions[rule.run].base;
            let members = &placed[first..];
            let offset = |p: &Placed<'_>| p.run.wrapping_sub(p.load);
            let initialized = members.iter().filter(|p| !p.section.data.is_empty());
            let mut offsets = initialized.map(offset);
            let common = offsets.next();
            if offsets.any(|o| Some(o) != common) {
                return Err(LinkError::Malformed(
                    "sections with initial values are not in one piece; join or align them",
                ));
            }
            let start = members.first().map_or(base, |p| p.run);
            let end = members.last().map_or(base, |p| p.run + p.section.size);
            let load = members.first().map_or(base, |p| p.load);
            provided.push((format!("{prefix}_start"), start));
            provided.push((format!("{prefix}_end"), end));
            provided.push((format!("{prefix}_load"), load));
        }
    }
    Ok((placed, provided))
}

/// Final symbol table: same order and length as the input's, then unused provided symbols.
fn resolve<'a>(
    object: &Elf<'a>,
    placed: &[Placed<'_>],
    provided: &Provided,
) -> Result<Vec<OutSymbol>, LinkError> {
    let mut symbols = Vec::with_capacity(object.symbols.len() + provided.len());
    for s in &object.symbols {
        let given = provided.iter().find(|(name, _)| name == s.name);
        let mut out = OutSymbol {
            name: s.name.into(),
            value: s.value,
            size: s.size,
            info: s.info,
            other: s.other,
            section: None,
            defined: true,
        };
        match (s.section, given) {
            (elf::SHN_UNDEF, Some(&(_, value))) => out.value = value,
            // Reported when a relocation uses it.
            (elf::SHN_UNDEF, None) => out.defined = false,
            (_, Some(_)) => return Err(LinkError::Duplicate(s.name.into())),
            (elf::SHN_ABS, None) => {}
            (index, None) => match placed.iter().position(|p| p.input == usize::from(index)) {
                Some(at) => {
                    out.value = placed[at].run.wrapping_add(s.value);
                    out.section = Some(at);
                }
                // A symbol of an empty or a debug section has no address.
                None => out.defined = false,
            },
        }
        symbols.push(out);
    }
    for (name, value) in provided {
        if !object.symbols.iter().any(|s| s.name == name) {
            symbols.push(OutSymbol::absolute(name, *value));
        }
    }
    Ok(symbols)
}

fn relocate(
    object: &Elf<'_>,
    placed: &Placed<'_>,
    symbols: &[OutSymbol],
) -> Result<OutSection, LinkError> {
    let section = placed.section;
    let mut data = section.data.to_vec();
    let tables = object
        .sections
        .iter()
        .filter(|s| s.kind == elf::SHT_RELA && s.info as usize == placed.input);
    for r in tables.flat_map(elf::relocations) {
        let kind = match reloc::lookup(r.kind) {
            Lookup::Apply(kind) => kind,
            Lookup::Ignore => continue,
            Lookup::Unknown => {
                return Err(LinkError::UnsupportedRelocation {
                    section: section.name.into(),
                    offset: r.offset,
                    kind: r.kind,
                });
            }
        };
        if r.symbol == 0 && kind.is_pc_relative() {
            return Err(LinkError::Malformed(
                "branch relocation without a symbol; assemble with --no-reloc",
            ));
        }
        let symbol = symbols
            .get(r.symbol as usize)
            .filter(|_| (r.symbol as usize) < object.symbols.len())
            .ok_or(LinkError::Malformed("relocation names a missing symbol"))?;
        if r.symbol != 0 && !symbol.defined {
            return Err(LinkError::Undefined(symbol.name.clone()));
        }
        let at = r.offset as usize;
        let before =
            elf::word(&data, at).ok_or(LinkError::Malformed("relocation outside its section"))?;
        let target = symbol.value.wrapping_add(r.addend);
        let after = kind
            .apply(before, target, placed.run.wrapping_add(r.offset))
            .map_err(|value| LinkError::OutOfRange {
                section: section.name.into(),
                offset: r.offset,
                symbol: symbol.name.clone(),
                value,
            })?;
        data[at..at + 4].copy_from_slice(&after.to_le_bytes());
    }
    Ok(OutSection {
        name: section.name.into(),
        kind: section.kind,
        flags: section.flags,
        run: placed.run,
        load: placed.load,
        size: section.size,
        align: section.align.max(MIN_ALIGN),
        data,
    })
}
