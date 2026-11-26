use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("config parse error: {0}")]
    Parse(String),

    #[error("config validation failed: {0}")]
    Validation(String),

    #[error("config io error: {0}")]
    Io(String),
}

pub type ConfigResult<T> = Result<T, ConfigError>;
