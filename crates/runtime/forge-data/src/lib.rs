//! Data Runtime: memory helpers and query compilation over `forge-contracts::data`.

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
    compile_condition, compile_query_plan, escape_like_metacharacters, ColumnRef, CompareOperator,
    Condition, OrderBy, SelectQuery, SortDirection, TableRef,
};
pub use value::{Row, Statement, Value};

pub use forge_contracts::data::{
    FilterExpr, FilterOperator, Pagination, Projection, QueryPlan, SortSpec,
};
