//! Unified Forge kernel (composition primitives only — no HTTP/SQL/plugins).
//!
//! Modules mirror the former crates `forge-core`, `forge-di`, `forge-lifecycle`,
//! `forge-module`, `forge-config`, and `forge-context`.

pub mod config;
pub mod context;
pub mod core;
pub mod dev_mode;
pub mod di;
pub mod hot_swap;
pub mod lifecycle;
pub mod module;
pub mod runtime;

pub use dev_mode::{
    assert_safe_for_bind, dangerous_override, install_bind_context, is_loopback_bind,
    is_loopback_host, oauth_dry_run, payment_dry_run, sms_dry_run, ENV_OAUTH_DRY_RUN,
    ENV_PAYMENT_DRY_RUN, ENV_SMS_DRY_RUN,
};
pub use hot_swap::HotSwap;

/// Re-export so Module crates can submit via [`forge_module_registration!`] without
/// a direct `inventory` dependency.
pub use inventory;
