//! Host wiring slices — `host::build` only orchestrates.

pub mod activation_worker;
pub mod admin;
pub mod admin_scope;
#[cfg(feature = "agent-run")]
pub mod ai_runs;
#[cfg(feature = "module-ai")]
pub mod ai_runtime;
#[cfg(feature = "module-assistant")]
pub mod assistant_telemetry;
pub mod audience;
pub mod auth;
pub mod capability_preflight;
pub mod control_plane;
pub mod effective_auth;
pub mod enterprise_auth;
pub mod feature_gate;
pub mod http;
pub mod integration_drivers;
pub mod integrations_runtime;
pub mod jobs;
#[cfg(feature = "mcp-http")]
pub mod mcp_contrib;
#[cfg(feature = "member")]
pub mod member_drivers;
pub mod menu_app_validate;
pub mod menu_owners;
pub mod menu_seeds_fixture;
pub mod messaging_runtime;
pub mod modules;
pub mod oidc_login;
pub mod outbox;
pub mod password_change;
#[cfg(feature = "payment-alipay")]
pub mod payment_alipay;
#[cfg(feature = "module-payment")]
pub mod payment_config;
#[cfg(any(feature = "payment-wechat", feature = "payment-alipay"))]
pub mod payment_support;
#[cfg(feature = "payment-wechat")]
pub mod payment_wechat;
pub mod product_bootstrap;
pub mod product_listener;
pub mod product_scope;
pub mod providers;
pub mod rate_limit;
pub mod route_mount;
#[cfg(feature = "agent-run")]
pub mod runs_contrib;
pub mod secret_envelope;
pub mod seeds;
pub mod storage;
pub mod storage_runtime;
pub mod tenant_attachments;
pub mod tenant_product;
pub mod usage_sink;
pub mod verification_delivery;
pub mod webhook;

/// Durable-run wiring entry (assistant chat/KB is owned by `forge.module.assistant`).
#[cfg(feature = "agent-run")]
pub mod ai {
    pub use crate::wiring::ai_runs::{build_agent_runs, AgentRunHandles};
}
