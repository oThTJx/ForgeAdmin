//! Data Runtime contracts (ADR-006 / ADR-012). No SQL driver in this crate.

mod error;
mod executor;
mod memory;
mod migration;
mod query;
mod value;

pub use error::{DataError, DataResult};
pub use executor::{ExecutionResult, Executor, Transaction};
pub use memory::MemoryDatabase;
pub use migration::{MemoryMigrationStore, Migration, MigrationStore, Migrator};
pub use query::{
    ColumnRef, CompareOperator, Condition, OrderBy, SelectQuery, SortDirection, TableRef,
};
pub use value::{Row, Statement, Value};
