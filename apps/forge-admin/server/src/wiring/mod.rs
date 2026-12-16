//! Host wiring slices — `host::build` only orchestrates.

pub mod admin;
#[cfg(feature = "agent-run")]
pub mod ai_runs;
#[cfg(feature = "module-ai")]
pub mod ai_runtime;
#[cfg(feature = "module-assistant")]
pub mod assistant_telemetry;
pub mod audience;
pub mod auth;
pub mod capability_preflight;
pub mod enterprise_auth;
pub mod http;
pub mod integration_drivers;
pub mod integrations_runtime;
pub mod jobs;
#[cfg(feature = "mcp-http")]
pub mod mcp_contrib;
pub mod admin_scope;
pub mod feature_gate;
pub mod product_listener;
pub mod menu_app_validate;
pub mod menu_owners;
pub mod menu_seeds_fixture;
pub mod messaging_runtime;
pub mod modules;
pub mod outbox;
pub mod providers;
pub mod route_mount;
#[cfg(feature = "agent-run")]
pub mod runs_contrib;
pub mod seeds;
pub mod storage;
pub mod storage_runtime;
pub mod verification_delivery;

/// Durable-run wiring entry (assistant chat/KB is owned by `forge.module.assistant`).
#[cfg(feature = "agent-run")]
pub mod ai {
    pub use crate::wiring::ai_runs::{build_agent_runs, AgentRunHandles};
}
