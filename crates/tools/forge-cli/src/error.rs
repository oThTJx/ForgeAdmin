//! Stable CLI exit codes (Plan 06).

use std::fmt;
use std::process::ExitCode;

pub const SUCCESS: u8 = 0;
pub const OPERATIONAL: u8 = 1;
pub const USAGE: u8 = 2;
pub const VALIDATION: u8 = 3;
pub const INCOMPATIBLE_STATE: u8 = 4;

#[derive(Debug)]
pub enum CliError {
    Operational(String),
    Usage(String),
    Validation(String),
    IncompatibleState(String),
}

impl CliError {
    pub fn exit_code(&self) -> u8 {
        match self {
            Self::Operational(_) => OPERATIONAL,
            Self::Usage(_) => USAGE,
            Self::Validation(_) => VALIDATION,
            Self::IncompatibleState(_) => INCOMPATIBLE_STATE,
        }
    }

    pub fn into_exit(self) -> ExitCode {
        let code = self.exit_code();
        eprintln!("error: {self}");
        ExitCode::from(code)
    }
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Operational(m)
            | Self::Usage(m)
            | Self::Validation(m)
            | Self::IncompatibleState(m) => f.write_str(m),
        }
    }
}

impl From<String> for CliError {
    fn from(value: String) -> Self {
        Self::Operational(value)
    }
}

impl From<&str> for CliError {
    fn from(value: &str) -> Self {
        Self::Operational(value.to_string())
    }
}

pub type CliResult<T> = Result<T, CliError>;
