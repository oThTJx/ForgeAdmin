//! First-class AI assistant Module (`forge.module.assistant`).

#![forbid(unsafe_code)]

mod catalog;

pub use catalog::catalog_descriptor;

/// Stable Module id.
pub const MODULE_ID: &str = "forge.module.assistant";
