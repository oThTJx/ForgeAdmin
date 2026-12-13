//! Unified AI model control plane and gateway runtime.
//!
//! Business callers select a `RouteKey` via `forge_module_ai_api::AiGateway`.
//! They never hard-code vendor model names. Absent `[ai]` disables bootstrap
//! without failing profile load.

mod adapter;
mod admission;
mod billing;
mod budget;
mod credential;
mod effective;
mod egress;
mod gateway;
mod persistence;
mod preset;
mod profile_ai;
mod prompt;
mod retry;
mod route;
mod snapshot;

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
pub use budget::{BudgetLease, BudgetLedger, BudgetRequest, MemoryBudgetLedger};
pub use credential::{
    CredentialContext, CredentialHealth, CredentialLease, CredentialLimits, CredentialPool,
    ProviderCredential, SelectReason, SelectedCredential,
};
pub use effective::{
    summarize_effective_routes, EffectiveChainItem, EffectiveConfiguredTarget, EffectiveRouteRow,
    EffectiveRouteStatus,
};
pub use egress::{is_blocked_egress_ip, parse_host_ip, validate_base_url};
pub use gateway::{ModelGatewayBuilder, UnifiedModelGateway};
pub use persistence::{
    media_units_from_usage, AttemptRecord, InvocationFinish, InvocationSink, InvocationStart,
    MediaJobSink, MemoryInvocationSink, MemoryMediaJobSink, PromptSnapshot, RecordingAdmissionLog,
};
pub use preset::{
    AuthScheme, ParameterSchema, PresetEndpoint, PresetRegistry, ProviderPreset,
    RateLimitHeaderMap, RateLimitPolicy,
};
pub use profile_ai::{load_ai_profile, load_ai_profile_value, AiProfileError, AiProfileSection};
pub use prompt::{
    compile_prompt, prompt_ref, shared_prompt_store, CompiledPrompt, PromptDefinition,
    PromptFragment, PromptMessageTemplate, PromptStatus, PromptStore, PromptVarType,
    PromptVariable, PromptVersion, SharedPromptStore,
};
pub use retry::{classify_provider_error, classify_with_idempotency, RetryClass};
pub use route::{
    PromptBinding, ResolvedRoute, ResolvedTarget, RouteCatalog, RouteContext, RouteDefinition,
    RouteRequirements, RouteResolveError, RouteResolver, RouteTarget,
};
pub use snapshot::{
    prompt_binding, AdmissionPolicyCatalog, AdmissionPolicyRecord, BudgetPolicyCatalog,
    BudgetPolicyRecord, ConformanceState, ControlPlaneCandidate, ControlPlaneSnapshot,
    EndpointBinding, HttpMethod, ModelDeployment, OperationCapabilities, ParameterOverrides,
    PromptCatalog, PromptRecord, ProviderConnection, SharedControlPlane, SnapshotError,
    SnapshotStore, EMPTY_PARAMETER_OVERRIDES,
};
