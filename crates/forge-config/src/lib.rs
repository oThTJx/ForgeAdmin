//! Config loading with validation before Running (KERNEL-MVP step 6).

mod error;
mod loader;
mod validate;

pub use error::{ConfigError, ConfigResult};
pub use loader::{load_from_str, load_toml_file, load_with_env, overlay_env};
pub use validate::Validate;
