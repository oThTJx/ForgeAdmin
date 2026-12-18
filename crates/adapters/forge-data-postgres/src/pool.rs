use crate::convert::{bind_statement, map_sqlx, row_from_pg};
use forge_contracts::kernel::core as kernel_core;
use forge_data::{
    run_in_transaction, DataError, DataResult, ExecutionResult, Executor, Row, Statement,
    Transaction, UnitOfWork, UowFuture,
};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::postgres::PgRow;
use sqlx::{PgPool, Postgres, Transaction as SqlxTransaction};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::Mutex;

/// Pool sizing / lifetime knobs (env: `FORGE_DB_*`).
#[derive(Clone, Debug)]
pub struct PgPoolConfig {
    pub max_connections: u32,
    pub min_connections: u32,
    pub acquire_timeout: Duration,
    pub idle_timeout: Option<Duration>,
    pub max_lifetime: Option<Duration>,
}

impl Default for PgPoolConfig {
    fn default() -> Self {
        Self {
            max_connections: 10,
            min_connections: 0,
            acquire_timeout: Duration::from_secs(5),
            idle_timeout: Some(Duration::from_secs(600)),
            max_lifetime: Some(Duration::from_secs(1_800)),
        }
    }
}

impl PgPoolConfig {
    pub fn from_env() -> Self {
        let mut cfg = Self::default();
        if let Ok(v) = std::env::var("FORGE_DB_MAX_CONNECTIONS") {
            if let Ok(n) = v.parse::<u32>() {
                if n > 0 {
                    cfg.max_connections = n;
                }
            }
        }
        if let Ok(v) = std::env::var("FORGE_DB_MIN_CONNECTIONS") {
            if let Ok(n) = v.parse::<u32>() {
                cfg.min_connections = n.min(cfg.max_connections);
            }
        }
        if let Ok(v) = std::env::var("FORGE_DB_ACQUIRE_TIMEOUT_SECS") {
            if let Ok(n) = v.parse::<u64>() {
                if n > 0 {
                    cfg.acquire_timeout = Duration::from_secs(n);
                }
            }
        }
        if let Ok(v) = std::env::var("FORGE_DB_IDLE_TIMEOUT_SECS") {
            cfg.idle_timeout = v
                .parse::<u64>()
                .ok()
                .filter(|n| *n > 0)
                .map(Duration::from_secs);
        }
        if let Ok(v) = std::env::var("FORGE_DB_MAX_LIFETIME_SECS") {
            cfg.max_lifetime = v
                .parse::<u64>()
                .ok()
                .filter(|n| *n > 0)
                .map(Duration::from_secs);
        }
        cfg
    }
}

#[derive(Clone)]
pub struct PgDatabase {
    default_pool: PgPool,
    connect: Option<PgConnectOptions>,
    cfg: PgPoolConfig,
    /// Leaked per-tenant / platform pools (process-lifetime; tenants are long-lived).
    tenant_pools: Arc<StdMutex<HashMap<String, &'static PgPool>>>,
}

const PLATFORM_POOL_KEY: &str = "__platform__";
const NO_TENANT_POOL_KEY: &str = "__no_tenant__";

fn tenant_pool_options(
    cfg: &PgPoolConfig,
    connect: &PgConnectOptions,
    tenant_id: String,
    platform: bool,
    tenant_product_id: String,
) -> PgPoolOptions {
    let mut opts = PgPoolOptions::new()
        .max_connections(cfg.max_connections)
        .min_connections(cfg.min_connections)
        .acquire_timeout(cfg.acquire_timeout);
    if let Some(idle) = cfg.idle_timeout {
        opts = opts.idle_timeout(idle);
    }
    if let Some(life) = cfg.max_lifetime {
        opts = opts.max_lifetime(life);
    }
    let _ = connect;
    opts.after_connect(move |conn, _meta| {
        let tenant_id = tenant_id.clone();
        let platform = if platform { "on" } else { "off" };
        let tenant_product_id = tenant_product_id.clone();
        Box::pin(async move {
            sqlx::query(
                "SELECT set_config('app.tenant_id', $1, false),
                        set_config('app.platform', $2, false),
                        set_config('app.tenant_product_id', $3, false)",
            )
            .bind(tenant_id)
            .bind(platform)
            .bind(tenant_product_id)
            .execute(&mut *conn)
            .await?;
            Ok(())
        })
    })
}

impl PgDatabase {
    pub async fn connect(database_url: &str) -> DataResult<Self> {
        Self::connect_with(database_url, &PgPoolConfig::from_env()).await
    }

    pub async fn connect_with(database_url: &str, cfg: &PgPoolConfig) -> DataResult<Self> {
        let connect = database_url
            .parse::<PgConnectOptions>()
            .map_err(|e| DataError::Message(e.to_string()))?;
        let default_pool = tenant_pool_options(
            cfg,
            &connect,
            kernel_core::SINGLE_TENANT_ID.to_string(),
            false,
            String::new(),
        )
        .connect_lazy_with(connect.clone());
        Ok(Self {
            default_pool,
            connect: Some(connect),
            cfg: cfg.clone(),
            tenant_pools: Arc::new(StdMutex::new(HashMap::new())),
        })
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self {
            default_pool: pool,
            connect: None,
            cfg: PgPoolConfig::default(),
            tenant_pools: Arc::new(StdMutex::new(HashMap::new())),
        }
    }

    /// Pool for the current task-local tenant. RLS policies read the per-pool
    /// `app.tenant_id` / `app.platform` session settings set on connect.
    pub fn pool(&self) -> &PgPool {
        let Some(connect) = self.connect.as_ref() else {
            return &self.default_pool;
        };
        let (key, tenant_id, platform, tenant_product_id) =
            if let Some(scope) = kernel_core::current_tenant_product() {
                (
                    format!(
                        "tenant:{}:product:{}",
                        scope.tenant_id.as_str(),
                        scope.tenant_product_id
                    ),
                    scope.tenant_id.as_str().to_string(),
                    false,
                    scope.tenant_product_id,
                )
            } else {
                match kernel_core::current_tenant() {
                    Some(kernel_core::TenantContext::Tenant(id)) => (
                        format!("tenant:{}", id.as_str()),
                        id.as_str().to_string(),
                        false,
                        String::new(),
                    ),
                    Some(kernel_core::TenantContext::Global) => (
                        PLATFORM_POOL_KEY.to_string(),
                        String::new(),
                        true,
                        String::new(),
                    ),
                    None => (
                        NO_TENANT_POOL_KEY.to_string(),
                        "__no_tenant__".into(),
                        false,
                        String::new(),
                    ),
                }
            };
        if let Some(pool) = self
            .tenant_pools
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
            .copied()
        {
            return pool;
        }
        let pool = tenant_pool_options(&self.cfg, connect, tenant_id, platform, tenant_product_id)
            .connect_lazy_with(connect.clone());
        let leaked: &'static PgPool = Box::leak(Box::new(pool));
        self.tenant_pools
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, leaked);
        leaked
    }

    pub async fn begin(&self) -> DataResult<PgTransaction> {
        let tx = self.pool().begin().await.map_err(map_sqlx)?;
        Ok(PgTransaction {
            inner: Mutex::new(Some(tx)),
            open: AtomicBool::new(true),
        })
    }

    /// Begin → run `work` → commit on `Ok` / rollback on `Err`.
    pub async fn transaction<T, F>(&self, work: F) -> DataResult<T>
    where
        F: for<'a> AsyncFnOnce(&'a PgTransaction) -> DataResult<T>,
    {
        let tx = self.begin().await?;
        run_in_transaction(tx, work).await
    }

    /// Cheap liveness probe against the pool (`SELECT 1`).
    pub async fn ping(&self) -> DataResult<()> {
        sqlx::query("SELECT 1")
            .execute(self.pool())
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
            let result = query.execute(self.pool()).await.map_err(map_sqlx)?;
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
            let row: Option<PgRow> = query.fetch_optional(self.pool()).await.map_err(map_sqlx)?;
            row.map(|r| row_from_pg(&r)).transpose()
        })
    }

    fn fetch_all<'a>(
        &'a self,
        statement: Statement,
    ) -> Pin<Box<dyn Future<Output = DataResult<Vec<Row>>> + Send + 'a>> {
        Box::pin(async move {
            let query = bind_statement(&statement.sql, &statement.parameters)?;
            let rows: Vec<PgRow> = query.fetch_all(self.pool()).await.map_err(map_sqlx)?;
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

impl UnitOfWork for PgDatabase {
    type Tx = PgTransaction;

    fn begin<'a>(&'a self) -> UowFuture<'a, Self::Tx> {
        Box::pin(async move { self.begin().await })
    }
}

impl Drop for PgTransaction {
    fn drop(&mut self) {
        if self.open.load(Ordering::Acquire) {
            if let Some(tx) = self.inner.get_mut().take() {
                // Dropping sqlx::Transaction rolls back when not committed.
                drop(tx);
            }
            self.open.store(false, Ordering::Release);
        }
    }
}
