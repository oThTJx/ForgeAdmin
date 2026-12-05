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
    load_ai_config, AiConfig, AiLimits, ConfigError, ProviderConfig, ProviderEndpoint, Purpose,
};
pub use executor::{
    execute, CircuitBreaker, ExecuteError, ExecutionReport, FallbackReason, GatewayError,
    ModelGateway,
};
pub use openai_compat::OpenAiCompatProvider;
pub use provider::{
    Completion, CompletionRequest, Message, MessageRole, Provider, ProviderError, ToolCall,
    ToolSpec, Usage,
};
pub use registry::{ModelCapabilities, ModelDescriptor, ModelId, ModelRegistry};
pub use router::{resolve, Requirements, RouteError};
pub use usage::{
    actual_cost_micros, estimate_cost_micros, estimate_prompt_tokens, BudgetCheck, BudgetExceeded,
    BudgetLedger, UsageRecord,
};
