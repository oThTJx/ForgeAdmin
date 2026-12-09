//! Host HTTP surface (non-CRUD handlers).

pub mod egress;
pub mod handlers;
#[cfg(feature = "mcp-http")]
pub mod mcp;
pub mod realtime;
#[cfg(feature = "agent-run")]
pub mod runs;

pub use handlers::{docs, health, DbPing, MetricsDoc, MetricsQuery, OpenApiDoc, ReadyDeps};
#[cfg(feature = "mcp-http")]
pub use mcp::{mcp_audit, mcp_http, mcp_tools, McpHttpGateway};
pub use realtime::{realtime_ws, RealtimeState};
#[cfg(feature = "agent-run")]
pub use runs::{
    get_run, get_run_artifacts, get_run_steps, list_run_kinds, list_runs, restart_run, review_run,
    start_run, RunExecutor, RunsGateway,
};
