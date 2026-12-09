//! Optional durable-run wiring.
//!
//! Chat consumers use [`forge_module_ai_api::AiGateway`] + RouteKey.
//! Operator/customer assistant HTTP is owned by `forge.module.assistant`.

#[cfg(feature = "agent-run")]
pub use crate::wiring::ai_runs::{build_agent_runs, AgentRunHandles};
