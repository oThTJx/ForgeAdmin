//! Host HTTP surface (non-CRUD handlers).

pub mod ai_policy;
#[cfg(feature = "assistant")]
pub mod assistant;
#[cfg(feature = "assistant")]
pub mod customer_assistant;
pub mod egress;
pub mod handlers;
#[cfg(feature = "assistant")]
pub mod kb;
#[cfg(feature = "mcp-http")]
pub mod mcp;
pub mod realtime;
#[cfg(feature = "agent-run")]
pub mod runs;

#[cfg(feature = "assistant")]
pub use assistant::{assistant_chat, AssistantGateway};
#[cfg(feature = "assistant")]
pub use customer_assistant::{
    customer_assistant_chat, customer_assistant_escalate, CustomerAssistantGateway,
    CustomerPrincipal, CustomerSessionSigner, CUSTOMER_SESSION_SECRET_ENV,
};
pub use handlers::{docs, health, DbPing, MetricsDoc, MetricsQuery, OpenApiDoc, ReadyDeps};
#[cfg(feature = "assistant")]
pub use kb::{kb_rebuild, kb_search, kb_status, KbGateway};
#[cfg(feature = "mcp-http")]
pub use mcp::{mcp_audit, mcp_http, mcp_tools, McpHttpGateway};
pub use realtime::{realtime_ws, RealtimeState};
#[cfg(feature = "agent-run")]
pub use runs::{
    get_run, get_run_artifacts, get_run_steps, list_run_kinds, list_runs, restart_run, review_run,
    start_run, RunExecutor, RunsGateway,
};
