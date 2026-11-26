use crate::error::ConfigResult;

/// Build-time config check — failed validation must not reach Running.
pub trait Validate {
    fn validate(&self) -> ConfigResult<()>;
}
