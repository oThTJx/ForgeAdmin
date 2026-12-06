//! Model registry and `[ai]` profile policy (Plan 3A).
//!
//! Callers select a [`Purpose`]; they never hard-code vendor model names.
//! Absent `[ai]` disables the subsystem without failing profile load.

mod config;
mod executor;
mod openai_compat;
mod provider;
mod registry;
mod router;
mod usage;

pub use config::{
    ai_config_from_document, ai_config_to_document, load_ai_config, AiConfig, AiLimits,
    AiPolicyDocument, ConfigError, LimitsDocument, ModelDocument, ProviderConfig, ProviderDocument,
    Purpose,
};
pub use executor::{CircuitBreaker, FallbackReason, GatewayCompletion, GatewayError, ModelGateway};
pub use openai_compat::{message, OpenAiCompatProvider};
pub use provider::{
    Completion, CompletionRequest, Message, MessageRole, Provider, ProviderError, ProviderFuture,
    ToolCall, ToolSpec, Usage,
};
pub use registry::{ModelCapabilities, ModelDescriptor, ModelId, ModelRegistry};
pub use router::{resolve, Requirements, RouteError};
pub use usage::{
    actual_cost, estimate_prompt_tokens, estimate_reservation, BudgetCheck, BudgetExceeded,
    CallTimer, CostEstimate, UsageLedger, UsageRecord,
};
