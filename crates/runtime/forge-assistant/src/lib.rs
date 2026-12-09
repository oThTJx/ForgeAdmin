//! Forge assistant engine (Plan 3B). Feature-gated in the host binary.

mod confirmation;
mod context;
mod customer;
mod engine;
mod model_loop;
mod profile;
mod skill;
mod sources;
mod store;
mod tool_source;

pub use confirmation::{ConfirmationStore, PendingConfirmation};
pub use context::{assemble_prompt, ContextBudget};
pub use customer::{customer_tool_allowlist, require_customer, HandoffLog, HandoffRecord};
pub use engine::{
    chat, AssistantError, AssistantRuntime, AssistantSession, AuditRow, ChatInput, ChatReply,
};
pub use forge_agent::ToolDefinition;
pub use model_loop::{
    tool_call, GatewayModelLoop, ModelLoop, ModelLoopFuture, ModelStep, ReplyModel, ScriptedModel,
    ROUTE_ASSISTANT_OPERATOR_CHAT,
};
pub use profile::{
    load_profiles, load_profiles_from_toml, load_profiles_from_value, AssistantProfile, Audience,
    EscalationPolicy,
};
pub use skill::{apply_skills, load_skills, load_skills_from_value, AssistantSkill};
#[cfg(feature = "kb")]
pub use sources::{
    content_version, parse_index_file, DocAudience, DocHit, DocsToolSource, IndexedDoc, MemoryKb,
};
pub use sources::{CapabilityToolSource, McpToolSource, AUDIENCE_ATTR, PERMISSIONS_ATTR};
#[cfg(feature = "postgres")]
pub use sources::{PgDocsToolSource, PG_KB_SCHEMA_SQL};
pub use store::{
    ConversationState, ConversationStore, MemoryConversationStore, SessionId, StoreError, Turn,
    TurnRole,
};
pub use tool_source::{ToolCall, ToolResult, ToolSource, ToolSourceError};
