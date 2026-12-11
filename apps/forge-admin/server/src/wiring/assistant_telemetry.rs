//! Assistant SLO telemetry install point (Plan D Task D1).
//!
//! HTTP wiring calls [`forge_web_axum::install_metrics`] once. The assistant
//! Module binds [`forge_module_assistant::MetricsTelemetry`] from that install
//! when building [`forge_assistant::AssistantTurnService`].

#![cfg(feature = "module-assistant")]

pub use forge_module_assistant::MetricsTelemetry;
