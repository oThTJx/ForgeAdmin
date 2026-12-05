//! Model registry and `[ai]` profile policy (Plan 3A).
//!
//! Callers select a [`Purpose`]; they never hard-code vendor model names.
//! Absent `[ai]` disables the subsystem without failing profile load.

mod config;
mod registry;

pub use config::{load_ai_config, AiConfig, AiLimits, ConfigError, ProviderConfig, Purpose};
pub use registry::{ModelCapabilities, ModelDescriptor, ModelId, ModelRegistry};
