//! Host database schema lifecycle.
//!
//! - `migrations/` holds SQL only (`0001_baseline.sql`, later `NNNN_*.sql`).
//! - `schema.rs` is the host plan: baseline versions + compiled Module fragments.
//! - `runner.rs` applies/verifies/status and guards module removal.
//! - `rls.rs` installs and verifies tenant row-level security.

#[path = "migration_registry.generated.rs"]
mod migration_registry;
pub mod rls;
mod runner;
mod schema;

pub use runner::{
    apply, apply_at_host, assert_removal_guard, status, verify, OwnerMigrationStatus,
};
pub use schema::{
    all_module_fragments, assert_registry_matches, baseline_only_fragments,
    enabled_module_fragments, host_baseline_sql, host_versions, previous_host_version,
    upgrade_gate_required,
};
