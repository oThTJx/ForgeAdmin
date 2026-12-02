//! Named, ordered, checksummed seeder runtime.
//!
//! The ledger records successful runs only. Authors must keep seed writes
//! idempotent; the runner does not wrap arbitrary side effects in a transaction.

mod error;
mod registry;
mod runner;

#[cfg(feature = "postgres")]
mod postgres;

pub use error::{SeedError, SeedResult};
pub use registry::{context, report, SeedRegistry};
pub use runner::{
    MemorySeedLedger, SeedContext, SeedFuture, SeedLedger, SeedReport, SeedRunOutcome, SeedRunner,
    Seeder,
};

#[cfg(feature = "postgres")]
pub use postgres::{PgSeedStore, DEFAULT_SEED_LOCK_KEY, SCHEMA_SQL as PG_SEED_SCHEMA_SQL};
