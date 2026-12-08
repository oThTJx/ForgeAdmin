//! Host wiring slices — `host::build` only orchestrates.

pub mod admin;
/// AI policy HotSwap is always on (Admin `/admin/ai/*`); assistant/agent-run stay feature-gated inside.
pub mod ai;
pub mod ai_gateway;
#[cfg(feature = "assistant-kb")]
pub mod ai_kb;
#[cfg(feature = "agent-run")]
pub mod ai_runs;
#[cfg(feature = "assistant")]
pub mod assistant_contrib;
pub mod audience;
pub mod auth;
pub mod capability_preflight;
pub mod enterprise_auth;
pub mod http;
pub mod integration_drivers;
pub mod integrations_runtime;
pub mod jobs;
#[cfg(feature = "assistant")]
pub mod kb_contrib;
#[cfg(feature = "mcp-http")]
pub mod mcp_contrib;
pub mod menu_owners;
pub mod menu_seeds_fixture;
pub mod modules;
pub mod outbox;
pub mod providers;
pub mod route_mount;
#[cfg(feature = "agent-run")]
pub mod runs_contrib;
pub mod seeds;
pub mod storage;
