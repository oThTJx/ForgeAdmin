//! Host wiring slices — `host::build` only orchestrates.

pub mod admin;
/// AI policy HotSwap is always on (Admin `/admin/ai/*`); assistant/agent-run stay feature-gated inside.
pub mod ai;
#[cfg(feature = "assistant")]
pub mod assistant_contrib;
#[cfg(feature = "assistant")]
pub mod kb_contrib;
#[cfg(feature = "mcp-http")]
pub mod mcp_contrib;
#[cfg(feature = "agent-run")]
pub mod runs_contrib;
pub mod audience;
pub mod recipients;
pub mod auth;
pub mod capability_preflight;
pub mod di;
pub mod enterprise_auth;
pub mod http;
pub mod integrations_runtime;
pub mod jobs;
pub mod modules;
pub mod outbox;
pub mod providers;
pub mod seeds;
pub mod storage;
