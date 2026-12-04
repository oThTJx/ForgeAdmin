//! Data Runtime: memory helpers and query compilation over `forge-contracts::data`.

mod error;
mod executor;
mod memory;
mod migration;
mod query;
mod uow;
mod value;

pub use error::{DataError, DataResult};
pub use executor::{ExecutionResult, Executor, Transaction};

/// Typed handle Module factories pull from [`forge_kernel::module::ModuleBuildContext`].
#[derive(Clone)]
pub struct SharedExecutor(pub std::sync::Arc<dyn Executor>);
pub use memory::{MemoryDatabase, MemoryTransaction};
pub use migration::{
    AppliedMigration, MemoryMigrationStore, MemoryOwnedMigrationLedger, Migration,
    MigrationAttempt, MigrationAttemptOutcome, MigrationChecksum, MigrationIdentity,
    MigrationOwner, MigrationOwnerKind, MigrationStore, Migrator,
};
pub use query::{
    compile_condition, compile_query_plan, escape_like_metacharacters, ColumnRef, CompareOperator,
    Condition, OrderBy, SelectQuery, SortDirection, TableRef,
};
pub use uow::{run_in_transaction, UnitOfWork, UowFuture};
pub use value::{Row, Statement, Value};

pub use forge_contracts::data::{
    FilterExpr, FilterOperator, OutboxAppender, OutboxFuture, Pagination, PendingEvent, Projection,
    QueryPlan, SortSpec,
};
