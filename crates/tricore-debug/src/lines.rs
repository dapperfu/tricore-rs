use crate::image::{Load, LoadError, err};
use gimli::{
    AbbreviationsCacheStrategy, ColumnType, Dwarf, EndianSlice, LineProgramHeader, LittleEndian,
    Unit,
};
use std::collections::{BTreeMap, BTreeSet};

type Slice<'a> = EndianSlice<'a, LittleEndian>;

/// A place in the source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SourceLine<'a> {
    /// The path as recorded by the compiler, joined with its working directory.
    pub file: &'a str,
    pub line: u32,
    /// Zero when unknown.
    pub column: u32,
}

/// The code from `start` up to `end` belongs to one source position.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Row {
    start: u32,
    end: u32,
    file: u32,
    line: u32,
    column: u32,
    /// A good place for a breakpoint.
    statement: bool,
}

/// Source lines of a program, from its DWARF line programs (versions 2 to 5).
///
/// Purpose: Map addresses to source lines and back.
/// Rationale: A sorted table is built once, because a debugger asks often.
/// Requirements: None
/// Plans: 55@plans/20270101_013114_tricore-emulator-parallel-build.md
#[derive(Clone, Debug, Default)]
pub struct Lines {
    files: Vec<String>,
    /// Sorted by start address.
    rows: Vec<Row>,
    /// Units that could not be read. The others are still usable.
    pub notes: Vec<String>,
}

fn damaged(e: gimli::Error) -> LoadError {
    LoadError(format!("the line information is damaged: {e}"))
}

fn is_separator(c: char) -> bool {
    c == '/' || c == '\\'
}

/// Joins paths of either host system.
fn join(directory: &str, name: &str) -> String {
    let drive = |p: &str| p.as_bytes().get(1) == Some(&b':');
    if directory.is_empty() || name.starts_with(is_separator) || drive(name) {
        return name.into();
    }
    let separator = if directory.contains('\\') { '\\' } else { '/' };
    format!(
        "{}{separator}{name}",
        directory.trim_end_matches(is_separator)
    )
}

/// True when `path` ends with the components of `suffix`.
fn names_file(path: &str, suffix: &str) -> bool {
    path.strip_suffix(suffix).is_some_and(|rest| {
        rest.is_empty() || rest.ends_with(is_separator) || suffix.starts_with(is_separator)
    })
}

impl Lines {
    /// `section` returns the content of a section by name, or nothing.
    pub(crate) fn parse<'a>(section: impl Fn(&str) -> &'a [u8]) -> Load<Self> {
        let load = |id: gimli::SectionId| Ok(EndianSlice::new(section(id.name()), LittleEndian));
        let mut dwarf = Dwarf::load(load).map_err(damaged)?;
        dwarf.populate_abbreviations_cache(AbbreviationsCacheStrategy::Duplicates);
        let size = section(".debug_line").len();
        let mut builder = Builder {
            dwarf: &dwarf,
            lines: Lines::default(),
            ids: BTreeMap::new(),
            rows_left: size,
            path_bytes_left: size.saturating_mul(16).saturating_add(1 << 20),
        };
        let mut seen = BTreeSet::new();
        let mut units = dwarf.units();
        loop {
            let unit = match units.next() {
                Ok(Some(header)) => dwarf.unit(header),
                Ok(None) => break,
                Err(e) => {
                    builder.lines.notes.push(damaged(e).0);
                    break;
                }
            };
            let result = unit.map_err(damaged).and_then(|unit| {
                let program = unit.line_program.as_ref();
                // Partial units can share the program of another unit.
                match program.map(|p| p.header().offset().0) {
                    Some(at) if seen.insert(at) => builder.unit(&unit),
                    _ => Ok(()),
                }
            });
            if let Err(e) = result {
                builder.lines.notes.push(e.0);
            }
        }
        let mut lines = builder.lines;
        lines.rows.sort_unstable();
        lines.rows.dedup();
        Ok(lines)
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Paths of all files that have code.
    pub fn files(&self) -> &[String] {
        &self.files
    }

    /// The source position of an address.
    pub fn at(&self, address: u32) -> Option<SourceLine<'_>> {
        let at = self.rows.partition_point(|r| r.start <= address);
        let r = self.rows.get(at.checked_sub(1)?)?;
        // Line 0 marks code without a source line.
        if address >= r.end || r.line == 0 {
            return None;
        }
        Some(SourceLine {
            file: self.files.get(r.file as usize)?,
            line: r.line,
            column: r.column,
        })
    }

    /// Addresses where the code of a source line starts. `file` may be the end of a path.
    ///
    /// Purpose: Place breakpoints by source line.
    /// Constraints: When the line has no code, the next line of the file that has code is used.
    /// The first value of the result is the line that was used.
    pub fn addresses(&self, file: &str, line: u32) -> Option<(u32, Vec<u32>)> {
        let wanted: Vec<bool> = self.files.iter().map(|f| names_file(f, file)).collect();
        let in_file = |r: &&Row| wanted.get(r.file as usize) == Some(&true);
        let best = self
            .rows
            .iter()
            .filter(|r| r.statement && r.line >= line.max(1))
            .filter(in_file)
            .map(|r| r.line)
            .min()?;
        let mut found: Vec<u32> = vec![];
        // End of the previous row of this line, to join rows that differ only in column.
        let mut end = None;
        for r in self.rows.iter().filter(in_file).filter(|r| r.line == best) {
            if r.statement && end != Some(r.start) && found.last() != Some(&r.start) {
                found.push(r.start);
            }
            end = Some(r.end);
        }
        Some((best, found))
    }
}

struct Builder<'a> {
    dwarf: &'a Dwarf<Slice<'a>>,
    lines: Lines,
    ids: BTreeMap<String, u32>,
    /// Rows and path bytes that may still be stored. Each row of an honest file takes at least
    /// one byte of its line program, but hostile programs can share bytes.
    rows_left: usize,
    path_bytes_left: usize,
}

impl<'a> Builder<'a> {
    fn unit(&mut self, unit: &Unit<Slice<'a>>) -> Load<()> {
        let Some(program) = unit.line_program.clone() else {
            return Ok(());
        };
        // File numbers of this program that were used already.
        let mut files: BTreeMap<u64, u32> = BTreeMap::new();
        // The row whose end is not known yet.
        let mut open: Option<Row> = None;
        let mut starts = true;
        let mut removed = false;
        let mut rows = program.rows();
        while let Some((header, row)) = rows.next_row().map_err(damaged)? {
            self.rows_left = match self.rows_left.checked_sub(1) {
                Some(n) => n,
                None => return err("the line information has more rows than bytes"),
            };
            let Ok(address) = u32::try_from(row.address()) else {
                return err("the line information names an address above 32 bits");
            };
            if starts {
                // Linkers leave the lines of functions that they removed at address 0.
                removed = address == 0;
            }
            if let Some(r) = open.take().filter(|r| !removed && address > r.start) {
                self.lines.rows.push(Row { end: address, ..r });
            }
            starts = row.end_sequence();
            if starts || removed {
                continue;
            }
            let index = row.file_index();
            let file = match files.get(&index) {
                Some(id) => *id,
                None => {
                    let path = self.path(unit, header, index)?;
                    let id = self.intern(path)?;
                    files.insert(index, id);
                    id
                }
            };
            let narrow = |n: u64| u32::try_from(n).unwrap_or(0);
            open = Some(Row {
                start: address,
                end: address,
                file,
                line: row.line().map_or(0, |l| narrow(l.get())),
                column: match row.column() {
                    ColumnType::LeftEdge => 0,
                    ColumnType::Column(c) => narrow(c.get()),
                },
                statement: row.is_stmt(),
            });
        }
        Ok(())
    }

    fn path(
        &self,
        unit: &Unit<Slice<'a>>,
        header: &LineProgramHeader<Slice<'a>>,
        index: u64,
    ) -> Load<String> {
        let Some(file) = header.file(index) else {
            return err(format!("the line information has no file {index}"));
        };
        let text = |value| {
            let s = self.dwarf.attr_string(unit, value).map_err(damaged)?;
            Ok(s.to_string_lossy().into_owned())
        };
        let name = text(file.path_name())?;
        let directory = file.directory(header).map(text).transpose()?;
        let working = unit.comp_dir.map(|d| d.to_string_lossy());
        Ok(join(
            &working.unwrap_or_default(),
            &join(&directory.unwrap_or_default(), &name),
        ))
    }

    fn intern(&mut self, path: String) -> Load<u32> {
        if let Some(id) = self.ids.get(&path) {
            return Ok(*id);
        }
        self.path_bytes_left = match self.path_bytes_left.checked_sub(path.len()) {
            Some(n) => n,
            None => return err("the file names of the line information are too long"),
        };
        let id = self.lines.files.len() as u32;
        self.lines.files.push(path.clone());
        self.ids.insert(path, id);
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_both_host_systems() {
        assert_eq!(join("/w", "src/a.c"), "/w/src/a.c");
        assert_eq!(join("/w", "/abs/a.c"), "/abs/a.c");
        assert_eq!(join("C:\\w\\", "..\\a.c"), "C:\\w\\..\\a.c");
        assert_eq!(join("C:\\w", "D:/b/a.c"), "D:/b/a.c");
        assert_eq!(join("", "a.c"), "a.c");
        assert!(names_file("C:\\w\\main.c", "main.c"));
        assert!(names_file("/w/src/main.c", "src/main.c"));
        assert!(!names_file("/w/domain.c", "main.c"));
    }
}
