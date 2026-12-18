//! Config loading with validation before Running (KERNEL-MVP step 6).
//!
//! Kernel owns the shared error / `Validate` contracts and simple TOML+env
//! helpers. `SecretString` lives in `forge-secret`; no runtime crate may add a
//! second config loader beside this one.

mod error;
mod loader;
mod validate;

pub use error::{ConfigError, ConfigResult};
pub use loader::{load_from_str, load_toml_file, load_with_env, overlay_env};
pub use validate::Validate;
