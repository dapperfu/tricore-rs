//! What a command returns.

use std::fmt::Display;

/// Lets a script tell the kinds of result apart without reading text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Exit {
    Success = 0,
    /// An expectation of a scenario is not met.
    Failed = 1,
    /// The command line or a scenario file is wrong. Nothing was simulated.
    Usage = 2,
    /// The firmware cannot be read or loaded.
    Load = 3,
    /// The firmware uses something that has no model.
    Unsupported = 4,
    /// The simulation failed in another way.
    Simulation = 5,
}

/// The table that `help` prints.
pub const TABLE: &str = "\
Exit status:
  0  success
  1  an expectation of a scenario is not met
  2  error in the command line or in a scenario file
  3  the firmware cannot be read or loaded
  4  the firmware uses something that has no model
  5  the simulation failed
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub exit: Exit,
    pub message: String,
}

pub type Result<T> = std::result::Result<T, Failure>;

fn failure(exit: Exit, message: impl Display) -> Failure {
    Failure {
        exit,
        message: message.to_string(),
    }
}

/// An error in what the user wrote.
pub fn usage(message: impl Display) -> Failure {
    failure(Exit::Usage, message)
}
pub fn load(message: impl Display) -> Failure {
    failure(Exit::Load, message)
}
pub fn simulation(message: impl Display) -> Failure {
    failure(Exit::Simulation, message)
}

/// Writes a line to standard error. A closed standard error is no reason to end a simulation,
/// which `eprintln!` would do.
macro_rules! say {
    ($($text:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($text)*);
    }};
}
pub(crate) use say;

/// What a finished command prints and returns.
#[derive(Debug)]
pub struct Outcome {
    /// Text for standard output.
    pub text: String,
    pub exit: Exit,
    /// Explains an exit status other than success on standard error.
    pub note: Option<String>,
}

impl From<String> for Outcome {
    fn from(text: String) -> Self {
        Outcome {
            text,
            exit: Exit::Success,
            note: None,
        }
    }
}
