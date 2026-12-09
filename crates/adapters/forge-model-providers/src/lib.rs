//! Compiled AI protocol adapters (OpenAI / Anthropic / media).
//!
//! Depends on `forge-model` SPI; `forge-model` never depends on this crate.

#![forbid(unsafe_code)]

pub mod http;

use std::sync::Arc;

use forge_model::AdapterRegistry;

pub use http::{normalize_rate_limit_headers, EgressPolicy, GuardedHttpClient, RedactedHeader};

/// Register built-in adapters. Task 4 ships the HTTP harness; chat adapters land in later tasks.
pub fn register_builtins(_registry: &mut AdapterRegistry) -> Result<(), forge_module_ai_api::AiError> {
    let _ = Arc::new(());
    Ok(())
}
