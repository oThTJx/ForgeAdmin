//! AI control-plane persistence and bootstrap seed (Task 15).
//!
//! Module Contributions land in Task 16; this crate owns schema, stores, and seeds.

#![forbid(unsafe_code)]

mod schema;
mod seed;
#[cfg(feature = "postgres")]
mod store;

pub use schema::{migration_fragments, schema_mentions_legacy_policy, MODULE_ID, SCHEMA_SQL};
pub use seed::{AiBootstrapSeed, SeedPrompt, SeedRateLimitPolicy, SeedReport};

#[cfg(feature = "postgres")]
pub use seed::apply_if_control_plane_empty;
#[cfg(feature = "postgres")]
pub use store::{ControlPlaneStore, PgBudgetLedger, PgInvocationSink, PgMediaJobSink};
