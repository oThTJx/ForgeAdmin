use crate::convert::{bind_statement, map_sqlx, row_from_pg};
use forge_contracts::kernel::core as kernel_core;
use forge_data::{
    run_in_transaction, DataError, DataResult, ExecutionResult, Executor, Row, Statement,
    Transaction, UnitOfWork, UowFuture,
};
use sqlx::postgres::PgRow;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{PgPool, Postgres, Transaction as SqlxTransaction};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::Mutex;

/// Advisory-lock key that serializes schema bootstrap across processes.
const SCHEMA_BOOTSTRAP_LOCK_KEY: i64 = 0x666F_7267_655F_7363;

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
    /// Bounded LRU of per-tenant / per-product pools (see [`TenantPoolCache`]).
    tenant_pools: Arc<StdMutex<TenantPoolCache>>,
}

const PLATFORM_POOL_KEY: &str = "__platform__";
const NO_TENANT_POOL_KEY: &str = "__no_tenant__";

/// Maximum number of evictable tenant / product pools kept open.
const MAX_TENANT_POOLS_ENV: &str = "FORGE_PG_MAX_TENANT_POOLS";
const DEFAULT_MAX_TENANT_POOLS: usize = 32;
const MIN_MAX_TENANT_POOLS: usize = 2;

fn parse_max_tenant_pools(raw: Option<&str>) -> usize {
    raw.and_then(|value| value.trim().parse::<usize>().ok())
        .map(|value| value.max(MIN_MAX_TENANT_POOLS))
        .unwrap_or(DEFAULT_MAX_TENANT_POOLS)
}

fn max_tenant_pools_from_env() -> usize {
    let raw = std::env::var(MAX_TENANT_POOLS_ENV).ok();
    parse_max_tenant_pools(raw.as_deref())
}

/// Execution scope that selects a pool plus the session settings it applies.
struct PoolScope {
    key: String,
    tenant_id: String,
    platform: bool,
    tenant_product_id: String,
}

impl PoolScope {
    /// Platform and no-tenant pools are pinned: never evicted and not counted
    /// against the evictable capacity.
    fn pinned(&self) -> bool {
        self.key == PLATFORM_POOL_KEY || self.key == NO_TENANT_POOL_KEY
    }
}

fn current_scope() -> PoolScope {
    if let Some(scope) = kernel_core::current_tenant_product() {
        return PoolScope {
            key: format!(
                "tenant:{}:product:{}",
                scope.tenant_id.as_str(),
                scope.tenant_product_id
            ),
            tenant_id: scope.tenant_id.as_str().to_string(),
            platform: false,
            tenant_product_id: scope.tenant_product_id,
        };
    }
    match kernel_core::current_tenant() {
        Some(kernel_core::TenantContext::Tenant(id)) => PoolScope {
            key: format!("tenant:{}", id.as_str()),
            tenant_id: id.as_str().to_string(),
            platform: false,
            tenant_product_id: String::new(),
        },
        Some(kernel_core::TenantContext::Global) => PoolScope {
            key: PLATFORM_POOL_KEY.to_string(),
            tenant_id: String::new(),
            platform: true,
            tenant_product_id: String::new(),
        },
        None => PoolScope {
            key: NO_TENANT_POOL_KEY.to_string(),
            tenant_id: "__no_tenant__".into(),
            platform: false,
            tenant_product_id: String::new(),
        },
    }
}

fn tenant_pool_options(cfg: &PgPoolConfig, scope: &PoolScope) -> PgPoolOptions {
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
    let tenant_id = scope.tenant_id.clone();
    let platform = if scope.platform { "on" } else { "off" };
    let tenant_product_id = scope.tenant_product_id.clone();
    opts.after_connect(move |conn, _meta| {
        let tenant_id = tenant_id.clone();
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

/// Bounded LRU cache of per-scope Postgres pools.
///
/// [`PgDatabase::pool`] returns `&PgPool` borrowed from `&self`, so a pool that
/// an earlier call may still reference cannot be deallocated. Eviction therefore
/// separates the two concerns: the hot set stays bounded by `capacity`, the
/// evicted pool is closed (its server connections are released), and its handle
/// is parked in `retired` so outstanding borrows stay valid.
#[derive(Default)]
struct TenantPoolCache {
    /// Maximum number of evictable tenant / product pools.
    capacity: usize,
    /// Hot tenant / product pools.
    tenants: HashMap<String, Arc<PgPool>>,
    /// Evictable keys in recency order; front is the least recently used.
    recency: VecDeque<String>,
    /// Platform and no-tenant pools: pinned, never evicted, never counted.
    pinned: HashMap<String, Arc<PgPool>>,
    /// Evicted pools, closed but still allocated for outstanding `&PgPool` borrows.
    retired: Vec<Arc<PgPool>>,
}

impl TenantPoolCache {
    fn new(capacity: usize) -> Self {
        Self {
            // A zero capacity would evict the pool `pool()` is about to hand out.
            capacity: capacity.max(1),
            ..Self::default()
        }
    }

    /// Move `key` to the most-recently-used end of `recency`.
    fn mark_used(&mut self, key: &str) {
        if let Some(index) = self
            .recency
            .iter()
            .position(|candidate| candidate.as_str() == key)
        {
            self.recency.remove(index);
        }
        self.recency.push_back(key.to_string());
    }

    /// Return the live pool for `scope` and record the access; never evicts.
    fn touch(&mut self, scope: &PoolScope) -> Option<Arc<PgPool>> {
        if scope.pinned() {
            return self.pinned.get(&scope.key).cloned();
        }
        let pool = self.tenants.get(&scope.key).cloned()?;
        self.mark_used(&scope.key);
        Some(pool)
    }

    /// Insert a freshly built pool, then evict least-recently-used tenant /
    /// product pools until the evictable set fits `capacity`. Returns the
    /// evicted pools (already parked in `retired`) for closing outside the lock.
    fn insert(&mut self, scope: &PoolScope, pool: Arc<PgPool>) -> Vec<Arc<PgPool>> {
        if scope.pinned() {
            self.pinned.insert(scope.key.clone(), pool);
            return Vec::new();
        }
        self.tenants.insert(scope.key.clone(), pool);
        self.mark_used(&scope.key);
        let mut evicted = Vec::new();
        while self.tenants.len() > self.capacity {
            let Some(victim) = self.recency.pop_front() else {
                break;
            };
            if let Some(pool) = self.tenants.remove(&victim) {
                evicted.push(Arc::clone(&pool));
                self.retired.push(pool);
            }
        }
        evicted
    }
}

/// Close pools that left the cache so their server connections are released.
/// Runs after the cache mutex is released because `close()` awaits.
fn close_evicted(evicted: Vec<Arc<PgPool>>) {
    if evicted.is_empty() {
        return;
    }
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => {
            for pool in evicted {
                runtime.spawn(async move {
                    pool.close().await;
                });
            }
        }
        // No async context to drive `close()`: shut the retained pools down on a
        // short-lived worker so their sockets are still released.
        Err(_) => {
            std::thread::spawn(move || {
                let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                else {
                    return;
                };
                runtime.block_on(async move {
                    for pool in evicted {
                        pool.close().await;
                    }
                });
            });
        }
    }
}

impl PgDatabase {
    pub async fn connect(database_url: &str) -> DataResult<Self> {
        Self::connect_with(database_url, &PgPoolConfig::from_env()).await
    }

    pub async fn connect_with(database_url: &str, cfg: &PgPoolConfig) -> DataResult<Self> {
        Self::connect_with_capacity(database_url, cfg, max_tenant_pools_from_env()).await
    }

    /// `connect_with` plus an explicit tenant / product pool cache capacity.
    async fn connect_with_capacity(
        database_url: &str,
        cfg: &PgPoolConfig,
        max_tenant_pools: usize,
    ) -> DataResult<Self> {
        let connect = database_url
            .parse::<PgConnectOptions>()
            .map_err(|e| DataError::Message(e.to_string()))?;
        let default_scope = PoolScope {
            key: format!("tenant:{}", kernel_core::SINGLE_TENANT_ID),
            tenant_id: kernel_core::SINGLE_TENANT_ID.to_string(),
            platform: false,
            tenant_product_id: String::new(),
        };
        let default_pool =
            tenant_pool_options(cfg, &default_scope).connect_lazy_with(connect.clone());
        Ok(Self {
            default_pool,
            connect: Some(connect),
            cfg: cfg.clone(),
            tenant_pools: Arc::new(StdMutex::new(TenantPoolCache::new(max_tenant_pools))),
        })
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self {
            default_pool: pool,
            connect: None,
            cfg: PgPoolConfig::default(),
            tenant_pools: Arc::new(StdMutex::new(TenantPoolCache::new(
                max_tenant_pools_from_env(),
            ))),
        }
    }

    /// Pool for the current task-local tenant. RLS policies read the per-pool
    /// `app.tenant_id` / `app.platform` session settings set on connect.
    ///
    /// Take the cross-process schema-bootstrap lock.
    ///
    /// Concurrent `CREATE TABLE IF NOT EXISTS` from several hosts or workers
    /// can still collide in the catalog's internal type index, so every
    /// bootstrap path holds this advisory lock while it creates schema. The
    /// connection is held for the duration; pass it to
    /// [`Self::unlock_schema_bootstrap`] when the DDL is done.
    pub async fn lock_schema_bootstrap(
        &self,
    ) -> Result<sqlx::pool::PoolConnection<Postgres>, String> {
        let mut connection = self.pool().acquire().await.map_err(|e| e.to_string())?;
        sqlx::query("SELECT pg_advisory_lock($1)")
            .bind(SCHEMA_BOOTSTRAP_LOCK_KEY)
            .execute(&mut *connection)
            .await
            .map_err(|e| e.to_string())?;
        Ok(connection)
    }

    /// Release [`Self::lock_schema_bootstrap`]; failures are ignored because the
    /// lock dies with the session that holds it.
    pub async fn unlock_schema_bootstrap(
        &self,
        mut connection: sqlx::pool::PoolConnection<Postgres>,
    ) {
        let _ = sqlx::query("SELECT pg_advisory_unlock($1)")
            .bind(SCHEMA_BOOTSTRAP_LOCK_KEY)
            .execute(&mut *connection)
            .await;
    }

    /// Tenant / product pools live in a bounded LRU cache
    /// (`FORGE_PG_MAX_TENANT_POOLS`, default 32, minimum 2); the platform and
    /// no-tenant pools are pinned. An evicted pool is closed, so a statement
    /// issued through a borrow taken before that eviction answers `PoolClosed`
    /// instead of reusing a stale connection.
    pub fn pool(&self) -> &PgPool {
        let Some(connect) = self.connect.as_ref() else {
            return &self.default_pool;
        };
        let scope = current_scope();
        let mut evicted = Vec::new();
        let pointer: *const PgPool = {
            let mut cache = self
                .tenant_pools
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            match cache.touch(&scope) {
                Some(pool) => Arc::as_ptr(&pool),
                None => {
                    let pool = Arc::new(
                        tenant_pool_options(&self.cfg, &scope).connect_lazy_with(connect.clone()),
                    );
                    evicted = cache.insert(&scope, Arc::clone(&pool));
                    Arc::as_ptr(&pool)
                }
            }
        };
        // The lock is released before `close()` is awaited.
        close_evicted(evicted);
        // SAFETY: `pointer` was obtained from the `Arc<PgPool>` stored in the
        // cache, which keeps a strong reference to every pool it has handed out
        // (`tenants` while hot, `pinned`, or `retired` after eviction) for as
        // long as the cache lives. The cache is reachable through `&self`, so
        // the pool allocation outlives the returned borrow, and it is only ever
        // read through shared references.
        unsafe { &*pointer }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Unroutable address: pools are created lazily, so no server is needed.
    const LAZY_URL: &str = "postgres://forge:forge@127.0.0.1:1/forge_lazy";

    async fn lazy_database(capacity: usize) -> PgDatabase {
        PgDatabase::connect_with_capacity(LAZY_URL, &PgPoolConfig::default(), capacity)
            .await
            .expect("lazy database")
    }

    fn tenant(id: &str) -> kernel_core::TenantContext {
        kernel_core::TenantContext::Tenant(kernel_core::TenantId::new(id).expect("tenant id"))
    }

    async fn tenant_pointer(db: &PgDatabase, id: &str) -> *const PgPool {
        kernel_core::with_tenant(tenant(id), async { db.pool() as *const PgPool }).await
    }

    async fn product_pointer(db: &PgDatabase, id: &str, product: &str) -> *const PgPool {
        let scope = kernel_core::TenantProductScope::new(
            kernel_core::TenantId::new(id).expect("tenant id"),
            product,
        )
        .expect("product scope");
        kernel_core::with_tenant_product(scope, async { db.pool() as *const PgPool }).await
    }

    async fn platform_pointer(db: &PgDatabase) -> *const PgPool {
        kernel_core::with_tenant(kernel_core::TenantContext::Global, async {
            db.pool() as *const PgPool
        })
        .await
    }

    /// Request without any tenant scope (`__no_tenant__`).
    fn untagged_pointer(db: &PgDatabase) -> *const PgPool {
        db.pool() as *const PgPool
    }

    fn with_cache<T>(db: &PgDatabase, inspect: impl FnOnce(&TenantPoolCache) -> T) -> T {
        let cache = db
            .tenant_pools
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        inspect(&cache)
    }

    #[test]
    fn tenant_pool_capacity_defaults_and_floor() {
        assert_eq!(parse_max_tenant_pools(None), DEFAULT_MAX_TENANT_POOLS);
        assert_eq!(parse_max_tenant_pools(Some("8")), 8);
        assert_eq!(parse_max_tenant_pools(Some(" 12 ")), 12);
        assert_eq!(
            parse_max_tenant_pools(Some("1")),
            MIN_MAX_TENANT_POOLS,
            "capacity below the floor is raised"
        );
        assert_eq!(parse_max_tenant_pools(Some("0")), MIN_MAX_TENANT_POOLS);
        assert_eq!(
            parse_max_tenant_pools(Some("not-a-number")),
            DEFAULT_MAX_TENANT_POOLS
        );
    }

    #[tokio::test]
    async fn tenant_pool_capacity_is_respected() {
        let db = lazy_database(2).await;
        for id in ["t1", "t2", "t3", "t4"] {
            tenant_pointer(&db, id).await;
        }
        with_cache(&db, |cache| {
            assert_eq!(cache.tenants.len(), 2, "hot set is bounded by capacity");
            assert!(
                cache.retired.len() >= 2,
                "evicted pools stay allocated for earlier borrows"
            );
        });
    }

    #[tokio::test]
    async fn tenant_product_pools_share_the_capacity() {
        let db = lazy_database(2).await;
        tenant_pointer(&db, "t1").await;
        product_pointer(&db, "t1", "product-a").await;
        product_pointer(&db, "t1", "product-b").await;
        with_cache(&db, |cache| {
            assert_eq!(cache.tenants.len(), 2);
            assert!(cache.tenants.contains_key("tenant:t1:product:product-b"));
            assert!(cache.tenants.contains_key("tenant:t1:product:product-a"));
            assert!(
                !cache.tenants.contains_key("tenant:t1"),
                "the tenant-only pool was the least recently used"
            );
        });
    }

    #[tokio::test]
    async fn platform_and_no_tenant_pools_are_pinned() {
        let db = lazy_database(2).await;
        let platform = platform_pointer(&db).await;
        let untagged = untagged_pointer(&db);
        for id in ["t1", "t2", "t3", "t4", "t5"] {
            tenant_pointer(&db, id).await;
        }
        with_cache(&db, |cache| {
            assert_eq!(cache.pinned.len(), 2, "both pinned pools stay cached");
            assert!(
                cache.pinned.contains_key(PLATFORM_POOL_KEY),
                "platform pool is never evicted"
            );
            assert!(
                cache.pinned.contains_key(NO_TENANT_POOL_KEY),
                "no-tenant pool is never evicted"
            );
            assert_eq!(cache.tenants.len(), 2, "tenant pools stay bounded");
        });
        assert_eq!(
            platform_pointer(&db).await,
            platform,
            "platform pool identity is stable"
        );
        assert_eq!(
            untagged_pointer(&db),
            untagged,
            "no-tenant pool identity is stable"
        );
    }

    #[tokio::test]
    async fn least_recently_used_pool_is_evicted() {
        let db = lazy_database(2).await;
        let t1 = tenant_pointer(&db, "t1").await;
        tenant_pointer(&db, "t2").await;
        assert_eq!(
            tenant_pointer(&db, "t1").await,
            t1,
            "a cache hit reuses the existing pool"
        );
        // t2 is now the least recently used entry.
        tenant_pointer(&db, "t3").await;
        with_cache(&db, |cache| {
            assert!(cache.tenants.contains_key("tenant:t1"));
            assert!(cache.tenants.contains_key("tenant:t3"));
            assert!(
                !cache.tenants.contains_key("tenant:t2"),
                "least recently used pool is evicted first"
            );
            assert_eq!(cache.tenants.len(), 2);
        });
    }

    #[tokio::test]
    async fn evicted_pool_is_recreated_on_demand() {
        let db = lazy_database(1).await;
        let first = tenant_pointer(&db, "t1").await;
        tenant_pointer(&db, "t2").await;
        with_cache(&db, |cache| {
            assert!(!cache.tenants.contains_key("tenant:t1"));
        });
        let second = tenant_pointer(&db, "t1").await;
        assert_ne!(
            first, second,
            "an evicted key gets a fresh pool instead of a stale handle"
        );
        with_cache(&db, |cache| {
            assert!(cache.tenants.contains_key("tenant:t1"));
            assert!(!cache.tenants.contains_key("tenant:t2"));
            assert_eq!(cache.tenants.len(), 1);
        });
    }

    #[tokio::test]
    async fn eviction_closes_the_pool() {
        let db = lazy_database(1).await;
        tenant_pointer(&db, "t1").await;
        tenant_pointer(&db, "t2").await;
        let mut closed = false;
        for _ in 0..200 {
            closed = with_cache(&db, |cache| {
                !cache.retired.is_empty() && cache.retired.iter().all(|pool| pool.is_closed())
            });
            if closed {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert!(
            closed,
            "an evicted pool is closed so its server connections are released"
        );
    }

    #[tokio::test]
    async fn from_pool_keeps_one_pool_for_every_scope() {
        let options = LAZY_URL
            .parse::<PgConnectOptions>()
            .expect("connect options");
        let db = PgDatabase::from_pool(PgPoolOptions::new().connect_lazy_with(options));
        let tagged = tenant_pointer(&db, "t1").await;
        assert_eq!(untagged_pointer(&db), tagged);
        assert_eq!(platform_pointer(&db).await, tagged);
        with_cache(&db, |cache| {
            assert!(cache.pinned.is_empty() && cache.tenants.is_empty());
        });
    }
}
