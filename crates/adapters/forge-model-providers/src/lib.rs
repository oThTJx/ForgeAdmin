//! Compiled AI protocol adapters (OpenAI / Anthropic / media).
//!
//! Depends on `forge-model` SPI; `forge-model` never depends on this crate.

#![forbid(unsafe_code)]

pub mod anthropic_messages;
mod common;
pub mod discover;
pub mod http;
pub mod media;
pub mod openai_chat;
pub mod openai_responses;
pub mod realtime;
pub mod translation;
pub mod vector;

use std::sync::Arc;

use forge_model::AdapterRegistry;

pub use anthropic_messages::AnthropicMessagesAdapter;
pub use discover::{list_openai_compatible_models, DiscoveredModel};
pub use http::{
    map_provider_http_error, normalize_rate_limit_headers, ByteStream, EgressPolicy,
    GuardedHttpClient, RedactedHeader,
};
pub use media::OpenAiMediaAdapter;
pub use openai_chat::OpenAiChatAdapter;
pub use openai_responses::OpenAiResponsesAdapter;
pub use realtime::OpenAiRealtimeAdapter;
pub use translation::TranslationAdapter;
pub use vector::{OpenAiEmbeddingAdapter, OpenAiStyleRerankAdapter};

/// Register built-in protocol adapters into the compile-time registry.
pub fn register_builtins(
    registry: &mut AdapterRegistry,
) -> Result<(), forge_module_ai_api::AiError> {
    let http = Arc::new(GuardedHttpClient::new(EgressPolicy::default())?);
    registry.register(Arc::new(OpenAiChatAdapter::with_shared(Arc::clone(&http))))?;
    registry.register(Arc::new(OpenAiResponsesAdapter::with_shared(Arc::clone(
        &http,
    ))))?;
    registry.register(Arc::new(AnthropicMessagesAdapter::with_shared(Arc::clone(
        &http,
    ))))?;
    registry.register(Arc::new(OpenAiEmbeddingAdapter::with_shared(Arc::clone(
        &http,
    ))))?;
    registry.register(Arc::new(OpenAiStyleRerankAdapter::with_shared(Arc::clone(
        &http,
    ))))?;
    registry.register(Arc::new(TranslationAdapter::with_shared(Arc::clone(&http))))?;
    registry.register(Arc::new(OpenAiMediaAdapter::with_shared(Arc::clone(&http))))?;
    registry.register(Arc::new(OpenAiRealtimeAdapter::with_shared(http)))?;
    Ok(())
}
