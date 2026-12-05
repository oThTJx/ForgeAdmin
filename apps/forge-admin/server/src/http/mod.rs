//! Host HTTP surface (non-CRUD handlers).

#[cfg(feature = "assistant")]
pub mod assistant;
pub mod handlers;
#[cfg(feature = "mcp-http")]
pub mod mcp;

#[cfg(feature = "assistant")]
pub use assistant::{assistant_chat, AssistantGateway};
pub use handlers::{
    docs, health, metrics, openapi, ready, realtime_ws, DbPing, MetricsDoc, OpenApiDoc,
};
#[cfg(feature = "mcp-http")]
pub use mcp::{mcp_http, McpHttpGateway};
