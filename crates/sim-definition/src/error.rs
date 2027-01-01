//! Problems in definitions, and the TOML reader.

use std::fmt;

use serde::de::DeserializeOwned;

/// One problem in a definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub file: String,
    /// The table and name of the entry, for example `pad P00.5`, or `line 12`.
    pub entry: String,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}: {}", self.file, self.entry, self.message)
    }
}

/// Why a device or board is not available.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DefinitionError {
    /// No definition has this name.
    Unknown {
        /// `device` or `board`.
        what: &'static str,
        name: String,
        known: Vec<String>,
    },
    /// The definition has errors. All of them are listed.
    Invalid(Vec<Problem>),
}

impl fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown { what, name, known } => {
                write!(f, "no {what} `{name}`; known: {}", known.join(", "))
            }
            Self::Invalid(problems) => {
                for (n, problem) in problems.iter().enumerate() {
                    let end = if n == 0 { "" } else { "\n" };
                    write!(f, "{end}{problem}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for DefinitionError {}

/// A named definition text.
#[derive(Clone, Copy, Debug)]
pub struct Text<'a> {
    pub file: &'a str,
    pub text: &'a str,
}

/// Parse one file. The error carries the line that the TOML parser reports.
pub(crate) fn parse<T: DeserializeOwned>(source: Text<'_>) -> Result<T, DefinitionError> {
    toml::from_str(source.text).map_err(|e| {
        let start = e.span().map_or(0, |s| s.start);
        let before = source.text.as_bytes().iter().take(start);
        let line = before.filter(|b| **b == b'\n').count() + 1;
        DefinitionError::Invalid(vec![Problem {
            file: source.file.to_owned(),
            entry: format!("line {line}"),
            message: e.message().to_owned(),
        }])
    })
}

/// Collects the problems of one file.
pub(crate) struct Report<'a> {
    file: &'a str,
    problems: Vec<Problem>,
}

impl<'a> Report<'a> {
    pub fn new(file: &'a str) -> Self {
        Self {
            file,
            problems: Vec::new(),
        }
    }

    pub fn add(&mut self, entry: impl Into<String>, message: impl Into<String>) {
        self.problems.push(Problem {
            file: self.file.to_owned(),
            entry: entry.into(),
            message: message.into(),
        });
    }

    /// Report every name that occurs twice in one table.
    pub fn unique<'n>(&mut self, table: &str, names: impl Iterator<Item = &'n str>) {
        let mut seen = std::collections::BTreeSet::new();
        for name in names {
            if !seen.insert(name) {
                self.add(format!("{table} {name}"), "is listed twice");
            }
        }
    }

    pub fn finish(self) -> Vec<Problem> {
        self.problems
    }
}
