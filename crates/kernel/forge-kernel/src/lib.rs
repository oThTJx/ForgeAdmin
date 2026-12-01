//! Unified Forge kernel (composition primitives only — no HTTP/SQL/plugins).
//!
//! Modules mirror the former crates `forge-core`, `forge-di`, `forge-lifecycle`,
//! `forge-module`, `forge-config`, and `forge-context`.

pub mod config;
pub mod context;
pub mod core;
pub mod di;
pub mod lifecycle;
pub mod module;
pub mod runtime;
