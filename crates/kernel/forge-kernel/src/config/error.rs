use thiserror::Error;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ConfigError {
    #[error("config parse error: {0}")]
    Parse(String),

    #[error("config validation failed: {0}")]
    Validation(String),

    /// Production / critical schemas reject undeclared fields.
    #[error("unknown critical configuration field `{field}`")]
    UnknownCritical { field: String },

    #[error("config io error: {0}")]
    Io(String),
}

pub type ConfigResult<T> = Result<T, ConfigError>;
