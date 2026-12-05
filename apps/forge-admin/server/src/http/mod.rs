//! Host HTTP surface (non-CRUD handlers).

#[cfg(feature = "assistant")]
pub mod assistant;
#[cfg(feature = "assistant")]
pub mod customer_assistant;
pub mod handlers;
#[cfg(feature = "mcp-http")]
pub mod mcp;
#[cfg(feature = "agent-run")]
pub mod runs;

#[cfg(feature = "assistant")]
pub use assistant::{assistant_chat, AssistantGateway};
#[cfg(feature = "assistant")]
pub use customer_assistant::{
    customer_assistant_chat, customer_assistant_escalate, CustomerAssistantGateway,
    CustomerPrincipal, CUSTOMER_ID_HEADER,
};
#[cfg(feature = "agent-run")]
pub use runs::{start_run, RunsGateway};
pub use handlers::{
    docs, health, metrics, openapi, ready, realtime_ws, DbPing, MetricsDoc, OpenApiDoc,
};
#[cfg(feature = "mcp-http")]
pub use mcp::{mcp_http, McpHttpGateway};
