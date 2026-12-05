//! Host wiring slices — `host::build` only orchestrates.

pub mod admin;
#[cfg(any(feature = "assistant", feature = "agent-run"))]
pub mod ai;
pub mod audience;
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
