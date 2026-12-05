//! Unified Forge kernel (composition primitives only — no HTTP/SQL/plugins).
//!
//! Modules mirror the former crates `forge-core`, `forge-di`, `forge-lifecycle`,
//! `forge-module`, `forge-config`, and `forge-context`.

pub mod config;
pub mod context;
pub mod core;
pub mod di;
pub mod hot_swap;
pub mod lifecycle;
pub mod module;
pub mod runtime;

pub use hot_swap::HotSwap;

/// Re-export so Module crates can submit via [`forge_module_registration!`] without
/// a direct `inventory` dependency.
pub use inventory;
