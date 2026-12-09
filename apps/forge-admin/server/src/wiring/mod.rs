//! Host wiring slices — `host::build` only orchestrates.

pub mod admin;
/// Durable-run wiring (Admin AI HTTP is owned by `forge.module.ai`;
/// assistant chat/KB by `forge.module.assistant`).
pub mod ai;
#[cfg(feature = "module-ai")]
pub mod ai_runtime;
#[cfg(feature = "agent-run")]
pub mod ai_runs;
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
