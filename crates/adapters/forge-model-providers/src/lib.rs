//! Compiled AI protocol adapters (OpenAI / Anthropic / media).
//!
//! Depends on `forge-model` SPI; `forge-model` never depends on this crate.

#![forbid(unsafe_code)]

pub mod http;
pub mod openai_chat;

use std::sync::Arc;

use forge_model::AdapterRegistry;

pub use http::{
    map_provider_http_error, normalize_rate_limit_headers, ByteStream, EgressPolicy,
    GuardedHttpClient, RedactedHeader,
};
pub use openai_chat::OpenAiChatAdapter;

/// Register built-in protocol adapters into the compile-time registry.
pub fn register_builtins(
    registry: &mut AdapterRegistry,
) -> Result<(), forge_module_ai_api::AiError> {
    let http = Arc::new(GuardedHttpClient::new(EgressPolicy::default())?);
    registry.register(Arc::new(OpenAiChatAdapter::with_shared(http)))?;
    Ok(())
}
