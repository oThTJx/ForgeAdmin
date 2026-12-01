//! Unit of work: commit on success, rollback on error or drop.

use crate::error::DataResult;
use crate::executor::Transaction;
use crate::memory::{MemoryDatabase, MemoryTransaction};
use std::future::Future;
use std::pin::Pin;

pub type UowFuture<'a, T> = Pin<Box<dyn Future<Output = DataResult<T>> + Send + 'a>>;

/// Runs `work` inside `tx`. Commits only when `work` returns `Ok`.
///
/// On `Err`, rolls back. An uncommitted [`MemoryTransaction`] also discards
/// staged writes on drop (panic safety).
pub async fn run_in_transaction<Tx, T, F>(mut tx: Tx, work: F) -> DataResult<T>
where
    Tx: Transaction,
    F: for<'a> AsyncFnOnce(&'a Tx) -> DataResult<T>,
{
    let result = work(&tx).await;
    match result {
        Ok(value) => {
            tx.commit().await?;
            Ok(value)
        }
        Err(err) => {
            let _ = tx.rollback().await;
            Err(err)
        }
    }
}

/// Capability to open transactions for atomic multi-statement work.
pub trait UnitOfWork: Send + Sync {
    type Tx: Transaction + Send;

    fn begin<'a>(&'a self) -> UowFuture<'a, Self::Tx>;
}

impl UnitOfWork for MemoryDatabase {
    type Tx = MemoryTransaction;

    fn begin<'a>(&'a self) -> UowFuture<'a, Self::Tx> {
        Box::pin(async move { Ok(MemoryDatabase::begin(self)) })
    }
}

impl MemoryDatabase {
    /// Begin → run `work` → commit on `Ok` / rollback on `Err`.
    pub async fn transaction<T, F>(&self, work: F) -> DataResult<T>
    where
        F: for<'a> AsyncFnOnce(&'a MemoryTransaction) -> DataResult<T>,
    {
        let tx = MemoryDatabase::begin(self);
        run_in_transaction(tx, work).await
    }
}
