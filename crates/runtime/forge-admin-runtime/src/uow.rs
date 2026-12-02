//! Object-safe Admin unit of work — begin a shared transaction for write + audit + outbox.

use crate::error::{AdminError, AdminResult};
use forge_data::{MemoryDatabase, Transaction};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type AdminUnitFuture<T> = Pin<Box<dyn Future<Output = AdminResult<T>> + Send + 'static>>;

/// Factory that opens a boxed transaction for Admin CRUD atomicity.
pub trait AdminUnitOfWork: Send + Sync {
    fn begin(&self) -> AdminUnitFuture<Box<dyn Transaction>>;
}

/// Memory-backed factory preserving `with_unit_of_work(MemoryDatabase)` compatibility.
pub struct MemoryAdminUnitOfWork {
    db: MemoryDatabase,
}

impl MemoryAdminUnitOfWork {
    pub fn new(db: MemoryDatabase) -> Self {
        Self { db }
    }
}

impl AdminUnitOfWork for MemoryAdminUnitOfWork {
    fn begin(&self) -> AdminUnitFuture<Box<dyn Transaction>> {
        let db = self.db.clone();
        Box::pin(async move {
            Ok(Box::new(MemoryDatabase::begin(&db)) as Box<dyn Transaction>)
        })
    }
}

/// Wrap a memory database as an [`AdminUnitOfWork`].
pub fn memory_unit_of_work(db: MemoryDatabase) -> Arc<dyn AdminUnitOfWork> {
    Arc::new(MemoryAdminUnitOfWork::new(db))
}

pub(crate) fn missing_uow() -> AdminError {
    AdminError::Message("unit of work is not configured".into())
}

pub(crate) fn outbox_requires_uow() -> AdminError {
    AdminError::Message("with_outbox requires a transaction factory".into())
}

#[cfg(feature = "postgres")]
impl AdminUnitOfWork for forge_data_postgres::PgDatabase {
    fn begin(&self) -> AdminUnitFuture<Box<dyn Transaction>> {
        let db = self.clone();
        Box::pin(async move {
            let tx = db
                .begin()
                .await
                .map_err(|e| AdminError::Message(e.to_string()))?;
            Ok(Box::new(tx) as Box<dyn Transaction>)
        })
    }
}
