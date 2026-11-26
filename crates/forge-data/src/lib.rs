//! Data Runtime contracts (ADR-006). No SQL driver in this crate.

mod error;
mod executor;
mod memory;
mod query;
mod value;

pub use error::{DataError, DataResult};
pub use executor::{ExecutionResult, Executor, Transaction};
pub use memory::MemoryDatabase;
pub use query::{
    ColumnRef, CompareOperator, Condition, SelectQuery, SortDirection, TableRef,
};
pub use value::{Row, Statement, Value};
