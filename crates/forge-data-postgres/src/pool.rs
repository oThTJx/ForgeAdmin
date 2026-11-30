use crate::convert::{bind_statement, map_sqlx, row_from_pg};
use forge_data::{DataError, DataResult, ExecutionResult, Executor, Row, Statement, Transaction};
use sqlx::postgres::PgPoolOptions;
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Postgres, Transaction as SqlxTransaction};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::sync::Mutex;

#[derive(Clone)]
pub struct PgDatabase {
    pool: PgPool,
}

impl PgDatabase {
    pub async fn connect(database_url: &str) -> DataResult<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .acquire_timeout(Duration::from_secs(5))
            .connect(database_url)
            .await
            .map_err(map_sqlx)?;
        Ok(Self { pool })
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn begin(&self) -> DataResult<PgTransaction> {
        let tx = self.pool.begin().await.map_err(map_sqlx)?;
        Ok(PgTransaction {
            inner: Mutex::new(Some(tx)),
            open: AtomicBool::new(true),
        })
    }

    /// Cheap liveness probe against the pool (`SELECT 1`).
    pub async fn ping(&self) -> DataResult<()> {
        sqlx::query("SELECT 1")
            .execute(&self.pool)
            .await
            .map(|_| ())
            .map_err(map_sqlx)
    }
}

impl Executor for PgDatabase {
    fn execute<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>> {
        Box::pin(async move {
            let query = bind_statement(&statement.sql, &statement.parameters)?;
            let result = query.execute(&self.pool).await.map_err(map_sqlx)?;
            Ok(ExecutionResult {
                rows_affected: result.rows_affected(),
            })
        })
    }

    fn fetch_one<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>> {
        Box::pin(async move {
            let query = bind_statement(&statement.sql, &statement.parameters)?;
            let row: Option<PgRow> = query.fetch_optional(&self.pool).await.map_err(map_sqlx)?;
            row.map(|r| row_from_pg(&r)).transpose()
        })
    }

    fn fetch_all<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
        Box::pin(async move {
            let query = bind_statement(&statement.sql, &statement.parameters)?;
            let rows: Vec<PgRow> = query.fetch_all(&self.pool).await.map_err(map_sqlx)?;
            rows.iter().map(row_from_pg).collect()
        })
    }
}

pub struct PgTransaction {
    inner: Mutex<Option<SqlxTransaction<'static, Postgres>>>,
    open: AtomicBool,
}

impl Executor for PgTransaction {
    fn execute<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<ExecutionResult>> + Send + 'a>> {
        Box::pin(async move {
            if !self.open.load(Ordering::Acquire) {
                return Err(DataError::Transaction("closed".into()));
            }
            let mut guard = self.inner.lock().await;
            let tx = guard
                .as_mut()
                .ok_or_else(|| DataError::Transaction("closed".into()))?;
            let query = bind_statement(&statement.sql, &statement.parameters)?;
            let result = query.execute(&mut **tx).await.map_err(map_sqlx)?;
            Ok(ExecutionResult {
                rows_affected: result.rows_affected(),
            })
        })
    }

    fn fetch_one<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Option<Row>>> + Send + 'a>> {
        Box::pin(async move {
            if !self.open.load(Ordering::Acquire) {
                return Err(DataError::Transaction("closed".into()));
            }
            let mut guard = self.inner.lock().await;
            let tx = guard
                .as_mut()
                .ok_or_else(|| DataError::Transaction("closed".into()))?;
            let query = bind_statement(&statement.sql, &statement.parameters)?;
            let row: Option<PgRow> = query.fetch_optional(&mut **tx).await.map_err(map_sqlx)?;
            row.map(|r| row_from_pg(&r)).transpose()
        })
    }

    fn fetch_all<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
        Box::pin(async move {
            if !self.open.load(Ordering::Acquire) {
                return Err(DataError::Transaction("closed".into()));
            }
            let mut guard = self.inner.lock().await;
            let tx = guard
                .as_mut()
                .ok_or_else(|| DataError::Transaction("closed".into()))?;
            let query = bind_statement(&statement.sql, &statement.parameters)?;
            let rows: Vec<PgRow> = query.fetch_all(&mut **tx).await.map_err(map_sqlx)?;
            rows.iter().map(row_from_pg).collect()
        })
    }
}

impl Transaction for PgTransaction {
    fn commit<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            if !self.open.load(Ordering::Acquire) {
                return Err(DataError::Transaction("closed".into()));
            }
            let tx = self
                .inner
                .get_mut()
                .take()
                .ok_or_else(|| DataError::Transaction("closed".into()))?;
            tx.commit().await.map_err(map_sqlx)?;
            self.open.store(false, Ordering::Release);
            Ok(())
        })
    }

    fn rollback<'a>(&'a mut self) -> Pin<Box<dyn Future<Output = DataResult<()>> + Send + 'a>> {
        Box::pin(async move {
            if !self.open.load(Ordering::Acquire) {
                return Err(DataError::Transaction("closed".into()));
            }
            if let Some(tx) = self.inner.get_mut().take() {
                tx.rollback().await.map_err(map_sqlx)?;
            }
            self.open.store(false, Ordering::Release);
            Ok(())
        })
    }
}
