//! Executor and transaction contracts (no driver).

use crate::data::error::DataResult;
use crate::data::value::{Row, Statement};
use std::future::Future;
use std::pin::Pin;

pub struct ExecutionResult {
    pub rows_affected: u64,
}

pub trait Executor: Send + Sync {
    fn execute<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>>;

    fn fetch_one<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>>;

    fn fetch_all<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>>;
}

pub trait Transaction: Executor {
    fn commit<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>>;

    fn rollback<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>>;
}
