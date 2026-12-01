//! PostgreSQL adapter for `forge-data` (ADR-012).
//!
//! Optional Capability Adapter — Kernel does not depend on this crate.

mod convert;
mod error;
mod migration;
mod pool;

pub use error::{PgAdaptError, PgAdaptResult};
pub use migration::{PgMigrationStore, PgPluginMigrationStore};
pub use pool::{PgDatabase, PgPoolConfig, PgTransaction};
