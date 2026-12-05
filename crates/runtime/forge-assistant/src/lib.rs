//! Forge assistant engine (Plan 3B). Feature-gated in the host binary.

mod confirmation;
mod context;
mod engine;
mod model_loop;
mod profile;
mod store;
mod tool_source;

pub use confirmation::{ConfirmationStore, PendingConfirmation};
pub use context::{assemble_prompt, ContextBudget};
pub use engine::{
    chat, AssistantError, AssistantRuntime, AssistantSession, AuditRow, ChatInput, ChatReply,
};
pub use model_loop::{tool_call, ModelLoop, ModelLoopFuture, ModelStep, ScriptedModel};
pub use profile::{load_profiles, load_profiles_from_toml, AssistantProfile, Audience, EscalationPolicy};
pub use store::{
    ConversationState, ConversationStore, MemoryConversationStore, SessionId, StoreError, Turn,
    TurnRole,
};
pub use forge_agent::ToolDefinition;
pub use tool_source::{ToolCall, ToolResult, ToolSource, ToolSourceError};
