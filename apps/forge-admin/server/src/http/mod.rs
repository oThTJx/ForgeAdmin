//! Host HTTP surface (non-CRUD handlers).

pub mod handlers;
#[cfg(feature = "mcp-http")]
pub mod mcp;

pub use handlers::{
    docs, health, metrics, openapi, ready, realtime_ws, DbPing, MetricsDoc, OpenApiDoc,
};
#[cfg(feature = "mcp-http")]
pub use mcp::{mcp_http, McpHttpGateway};
