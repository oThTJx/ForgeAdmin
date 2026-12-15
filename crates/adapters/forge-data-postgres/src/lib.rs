//! PostgreSQL adapter for `forge-data` (ADR-012).
//!
//! Optional Capability Adapter — Kernel does not depend on this crate.

mod convert;
mod error;
mod migration;
mod notify;
mod outbox;
mod pool;

pub use convert::map_sqlx;
pub use error::{PgAdaptError, PgAdaptResult};
pub use migration::{
    acquire_global_migrate_lock, list_applied_module_ids, MigrateLockGuard, PgMigrationStore,
};
pub use notify::ChannelNotify;
pub use outbox::{
    append_event_in, append_event_sqlx, append_event_via_pool, PgOutboxStore,
    SCHEMA_SQL as PG_OUTBOX_SCHEMA_SQL,
};
pub use pool::{PgDatabase, PgPoolConfig, PgTransaction};
