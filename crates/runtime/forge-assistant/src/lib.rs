//! Forge assistant turn runtime (durable AgentDriver + store).

mod agent_model;
mod agent_store;
mod audit;
mod audit_registry;
mod authority;
mod customer;
mod events;
mod history;
#[cfg(feature = "postgres")]
mod pg_agent_store;
mod profile;
mod skill;
mod sources;
mod telemetry;
mod tool_source;
mod turn;

pub use agent_model::{
    call_context_from, to_chat_request, GatewayAgentModel, ROUTE_ASSISTANT_OPERATOR_CHAT,
};
pub use agent_store::{
    AssistantAgentStore, AssistantFeedback, AssistantFeedbackEvalRow, AssistantMessage,
    AssistantResolvedRun, AssistantRunEvent, AssistantRunEventKind, AssistantStoreError,
    AssistantThread, AssistantThreadSummary, MemoryAssistantAgentStore, RunLease,
    ASSISTANT_AGENT_SCHEMA_SQL, ASSISTANT_FEEDBACK_SCHEMA_SQL, ASSISTANT_RETENTION_SCHEMA_SQL,
    ASSISTANT_THREAD_LIST_SCHEMA_SQL, ASSISTANT_TURN_DEDUPE_SCHEMA_SQL,
};
pub use audit::{
    AssistantAuditDecision, AssistantAuditRow, AssistantAuditSink, AssistantPageContext,
    MemoryAuditSink,
};
pub use audit_registry::with_audit;
pub use authority::{
    assert_resume_authority, assert_tool_still_authorized, strip_forged_tenant_args,
    AssistantRunMetadata, ResumeAuthorityError, ASSISTANT_RUN_METADATA_KEY,
};
pub use customer::{customer_tool_allowlist, require_customer, HandoffLog, HandoffRecord};
pub use events::{
    effect_for_approval, project_event, project_tool_result_payload, tool_summary, StoreEventSink,
};
pub use history::{build_history, HistoryPolicy, DEFAULT_HISTORY};
pub use forge_agent::{IdempotencySupport, ToolDefinition};
pub use forge_contracts::agent::ModelAttemptStore;
pub use forge_contracts::capability::EffectClass;
pub use forge_contracts::capability::{read_tenant_scope_from_identity, TenantScope};
#[cfg(feature = "postgres")]
pub use pg_agent_store::PgAssistantAgentStore;
pub use profile::{
    load_profiles, load_profiles_from_toml, load_profiles_from_value, AssistantProfile, Audience,
    EscalationPolicy,
};
pub use skill::{apply_skills, load_skills, load_skills_from_value, AssistantSkill};
#[cfg(feature = "kb")]
pub use sources::{
    content_version, docs_search_parameters, docs_search_result_value, parse_index_file, Citation,
    DocAudience, DocHit, DocsToolSource, IndexedDoc, MemoryKb, KB_MAX_CHARS, KB_MAX_HITS,
    PG_KB_TENANT_MIGRATION_SQL,
};
pub use sources::{
    CapabilityToolSource, McpFailMode, McpToolSource, AUDIENCE_ATTR, PERMISSIONS_ATTR,
};
#[cfg(feature = "postgres")]
pub use sources::{PgDocsToolSource, PG_KB_SCHEMA_SQL};
pub use telemetry::{
    event_kind_label, safe_arc_telemetry, safe_telemetry, terminal_outcome_label,
    AssistantTelemetry, CostLookup, NoopTelemetry,
};
pub use tool_source::{
    builtin_tool_schema, AssistantAuthority, AssistantTool, AssistantToolCatalog, ToolCall,
    ToolExecutionContext, ToolResult, ToolSource, ToolSourceError,
};
pub use turn::{
    AssistantTurnError, AssistantTurnService, TurnAccept, TurnInput, PERMISSION_APPROVAL_REVIEW,
};
