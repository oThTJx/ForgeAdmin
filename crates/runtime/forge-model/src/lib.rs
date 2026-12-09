//! Model registry and `[ai]` profile policy (Plan 3A).
//!
//! Callers select a [`Purpose`]; they never hard-code vendor model names.
//! Absent `[ai]` disables the subsystem without failing profile load.

mod adapter;
mod admission;
mod billing;
mod budget;
mod config;
mod credential;
mod executor;
mod gateway;
mod openai_compat;
mod persistence;
mod preset;
mod prompt;
mod provider;
mod registry;
mod route;
mod router;
mod snapshot;
mod usage;

pub use adapter::{
    AdapterCall, AdapterCallMeta, AdapterEventStream, AdapterFuture, AdapterOutcome,
    AdapterRegistry, AdapterStreamEvent, AdapterStreamFuture, MediaFuture, ProviderAdapter,
    RealtimeAdapterFuture,
};
pub use admission::{
    AdmissionContext, AdmissionController, AdmissionDecision, AdmissionLease,
    CompositeAdmissionController, InMemoryAdmissionController, RateLimitScope,
};
pub use billing::{estimate_cost, settle_cost, CostMicros};
pub use budget::{BudgetLedger, BudgetLease, BudgetRequest, MemoryBudgetLedger};
pub use credential::{
    CredentialContext, CredentialHealth, CredentialLease, CredentialLimits, CredentialPool,
    ProviderCredential, SelectReason, SelectedCredential,
};
pub use config::{
    ai_config_from_document, ai_config_to_document, load_ai_config, AiConfig, AiLimits,
    AiPolicyDocument, ConfigError, LimitsDocument, ModelDocument, ProviderConfig, ProviderDocument,
    Purpose,
};
pub use executor::{CircuitBreaker, FallbackReason, GatewayCompletion, GatewayError, ModelGateway};
pub use gateway::{ModelGatewayBuilder, UnifiedModelGateway};
pub use openai_compat::{message, OpenAiCompatProvider};
pub use persistence::{
    AttemptRecord, InvocationFinish, InvocationSink, InvocationStart, MediaJobSink,
    MemoryInvocationSink, MemoryMediaJobSink, PromptSnapshot, RecordingAdmissionLog,
};
pub use preset::{
    AuthScheme, ParameterSchema, PresetEndpoint, PresetRegistry, ProviderPreset, RateLimitHeaderMap,
    RateLimitPolicy,
};
pub use prompt::{
    compile_prompt, prompt_ref, CompiledPrompt, PromptDefinition, PromptFragment,
    PromptMessageTemplate, PromptStatus, PromptStore, PromptVarType, PromptVariable, PromptVersion,
};
pub use provider::{
    Completion, CompletionRequest, Message, MessageRole, Provider, ProviderError, ProviderFuture,
    ToolCall, ToolSpec, Usage,
};
pub use registry::{ModelCapabilities, ModelDescriptor, ModelId, ModelRegistry};
pub use route::{
    PromptBinding, ResolvedRoute, ResolvedTarget, RouteCatalog, RouteContext, RouteDefinition,
    RouteRequirements, RouteResolveError, RouteResolver, RouteTarget,
};
pub use router::{resolve, Requirements, RouteError};
pub use snapshot::{
    prompt_binding, AdmissionPolicyCatalog, AdmissionPolicyRecord, BudgetPolicyCatalog,
    BudgetPolicyRecord, ConformanceState, ControlPlaneCandidate, ControlPlaneSnapshot,
    EndpointBinding, HttpMethod, ModelDeployment, OperationCapabilities, ParameterOverrides,
    PromptCatalog, PromptRecord, ProviderConnection, SharedControlPlane, SnapshotError,
    SnapshotStore,
};
pub use usage::{
    actual_cost, estimate_prompt_tokens, estimate_reservation, BudgetCheck, BudgetExceeded,
    CallTimer, CostEstimate, UsageLedger, UsageRecord,
};
