//! Stable data contracts: values, executors, filters, and query plans.

mod error;
mod executor;
mod filter;
mod outbox;
mod query;
mod query_plan;
mod value;

pub use error::{DataError, DataResult};
pub use executor::{ExecutionResult, Executor, Transaction};
pub use filter::{FilterExpr, FilterOperator};
pub use outbox::{OutboxAppender, OutboxFuture, PendingEvent};
pub use query::{
    compile_condition, contains_pattern, ends_with_pattern, escape_like_metacharacters,
    starts_with_pattern, ColumnRef, CompareOperator, Condition, OrderBy, SelectQuery,
    SortDirection, TableRef,
};
pub use query_plan::{Pagination, Projection, QueryPlan, SortSpec};
pub use value::{Row, Statement, Value};
