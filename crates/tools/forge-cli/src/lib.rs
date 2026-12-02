//! Forge CLI library surface (command modules + exit codes) for tests and the `forge` binary.

pub mod commands;
pub mod error;
pub mod new_app;
pub mod workspace;

pub use error::{CliError, CliResult, INCOMPATIBLE_STATE, OPERATIONAL, SUCCESS, USAGE, VALIDATION};
