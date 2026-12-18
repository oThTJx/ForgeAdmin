//! Library surface for host integration tests and schema tooling.
//!
//! Test hosts should prefer [`config::AppConfig::for_test`] over mutating env vars.

pub mod app;
#[cfg(feature = "module-assistant")]
pub mod assistant_host;
pub mod catalog;
pub mod config;
pub mod control_plane;
pub mod database;
pub(crate) mod embedded;
pub mod events;
pub mod host;
pub mod host_services;
pub mod http;
pub mod listeners;
#[cfg(feature = "module-mall")]
pub mod mall_notifier;
pub mod minimal;
pub mod module_builds;
pub mod module_registry;
pub mod obs;
pub mod openapi;
pub mod ops;
pub mod products;
pub mod profile;
pub mod runtime;
pub mod seed;
pub mod wiring;
pub mod worker_host;

pub use openapi::{
    collect_host_admin_resources, collect_host_ui_slots, document_admin_specs_crud,
    record_schema_from_spec,
};

/// Host Cargo features compiled into this binary (build.rs `CARGO_FEATURE_*`).
pub fn compiled_features() -> &'static [&'static str] {
    crate::embedded::COMPILED_FEATURES
}
