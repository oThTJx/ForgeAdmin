> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Generic Cache Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Add an optional transport-neutral cache capability with memory and Redis implementations without making cache authoritative or mandatory.

**Architecture:** Stable key/TTL/error/value contracts live in `forge-contracts`. `forge-cache` provides namespacing and JSON helpers over a memory store. `forge-cache-redis` owns the Redis SDK.

**Tech Stack:** Rust 1.85, bytes, serde_json, Redis 1.x async connection manager, Tokio.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- Cache is optional; Redis may not become a mandatory host dependency.
- Cache is never authority for identity, status, permissions, or sessions.
- Missing and expired entries return `None`.
- Backend errors propagate and never become silent misses.
- No cache tags, get-or-populate, stampede locking, or distributed locks in this plan.

## Review Focus

- An empty or control-character key reaches Redis.
- Two services using the same raw key accidentally share values.
- A Redis outage becomes an authentication bypass or cache miss.
- TTL zero causes a key to live forever.
- JSON deserialization errors are reported as backend outages.

Each focus has an assertion in Tasks 1-4.

---

### Task 1: Define Cache Contracts

**Files:**
- Create: `crates/contracts/forge-contracts/src/cache/mod.rs`
- Modify: `crates/contracts/forge-contracts/src/lib.rs`
- Modify: `crates/contracts/forge-contracts/Cargo.toml`
- Test: `crates/contracts/forge-contracts/tests/public_api.rs`

**Interfaces:**

```rust
pub struct CacheKey(String);
pub struct CacheTtl(Duration);

impl CacheKey {
    pub fn new(raw: impl Into<String>) -> Result<Self, CacheError>;
    pub fn as_str(&self) -> &str;
}

impl CacheTtl {
    pub fn new(ttl: Duration) -> Result<Self, CacheError>;
    pub fn duration(&self) -> Duration;
}

pub enum CacheError {
    InvalidKey(String),
    InvalidTtl,
    Backend(String),
    Encoding(String),
}

pub trait CacheStore: Send + Sync {
    fn get<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, Option<Bytes>>;
    fn set<'a>(
        &'a self,
        key: &'a CacheKey,
        value: Bytes,
        ttl: Option<CacheTtl>,
    ) -> CacheFuture<'a, ()>;
    fn delete<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, ()>;
    fn exists<'a>(&'a self, key: &'a CacheKey) -> CacheFuture<'a, bool>;
}
```

- [x] **Step 1: Write failing contract tests**

Assert valid keys, reject empty/control/over-512-byte keys, and reject zero TTL.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-contracts --test public_api`

Expected: FAIL because `forge_contracts::cache` does not exist.

- [x] **Step 3: Implement the contracts**

Use `bytes::Bytes` as the opaque value. Keep the trait object-safe and return boxed futures.
`CacheError` is `Clone + PartialEq + Eq` so tests and callers can compare it.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-contracts --test public_api`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/contracts/forge-contracts/src/cache/mod.rs crates/contracts/forge-contracts/src/lib.rs crates/contracts/forge-contracts/Cargo.toml crates/contracts/forge-contracts/tests/public_api.rs Cargo.lock
git commit -m "feat: define cache contracts"
```

### Task 2: Implement Memory Store And Namespaced Facade

**Files:**
- Create: `crates/runtime/forge-cache/Cargo.toml`
- Create: `crates/runtime/forge-cache/src/lib.rs`
- Create: `crates/runtime/forge-cache/src/memory.rs`
- Create: `crates/runtime/forge-cache/src/cache.rs`
- Modify: `Cargo.toml`
- Test: `crates/runtime/forge-cache/tests/cache.rs`

**Interfaces:**

```rust
pub struct MemoryCacheStore { /* TTL-aware map */ }

#[derive(Clone)]
pub struct Cache {
    /* Arc<dyn CacheStore> + namespace */
}

impl Cache {
    pub fn new(namespace: impl Into<String>, store: Arc<dyn CacheStore>) -> Result<Self, CacheError>;
    pub async fn get(&self, key: &str) -> Result<Option<Bytes>, CacheError>;
    pub async fn set(&self, key: &str, value: Bytes, ttl: Option<Duration>)
        -> Result<(), CacheError>;
    pub async fn forget(&self, key: &str) -> Result<(), CacheError>;
    pub async fn exists(&self, key: &str) -> Result<bool, CacheError>;
    pub async fn get_json<T: DeserializeOwned>(&self, key: &str)
        -> Result<Option<T>, CacheError>;
    pub async fn set_json<T: Serialize>(
        &self,
        key: &str,
        value: &T,
        ttl: Option<Duration>,
    ) -> Result<(), CacheError>;
}
```

- [x] **Step 1: Write failing memory/facade tests**

Cover get/set/delete/exists, expiry, overwrite, namespace isolation, JSON roundtrip, malformed
JSON, and propagation from a store that returns `Backend("offline")`.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-cache --test cache`

Expected: FAIL because the crate does not exist.

- [x] **Step 3: Implement memory and facade behavior**

Use a mutex-protected `HashMap`; remove expired entries on access. Build the final key as
`{namespace}:{validated key}`. Map JSON errors to `CacheError::Encoding`.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-cache --test cache`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/runtime/forge-cache
git commit -m "feat: add generic cache runtime"
```

### Task 3: Implement Redis Adapter

**Files:**
- Create: `crates/adapters/forge-cache-redis/Cargo.toml`
- Create: `crates/adapters/forge-cache-redis/src/lib.rs`
- Modify: `Cargo.toml`
- Test: `crates/adapters/forge-cache-redis/tests/redis_cache.rs`

**Interfaces:**

```rust
pub struct RedisCacheStore { /* ConnectionManager */ }

impl RedisCacheStore {
    pub async fn connect(url: &str, prefix: impl Into<String>) -> Result<Self, CacheError>;
}
```

- [x] **Step 1: Write memory-safe unit tests and an ignored Redis test**

Unit-test `prefixed_key(prefix, key)` and `ttl_seconds(CacheTtl)` as pure helpers. Add
`#[tokio::test] #[ignore]` integration coverage for set/get/delete/exists/expiry using
`FORGE_REDIS_URL`.

- [x] **Step 2: Run unit tests to verify failure**

Run: `cargo test -p forge-cache-redis`

Expected: FAIL because the adapter does not exist.

- [x] **Step 3: Implement Redis operations**

Clone `ConnectionManager` per operation. Use `SET EX` when TTL is present, `SET` otherwise,
`GET`, `DEL`, and `EXISTS`. Map every Redis error to `CacheError::Backend`.

- [x] **Step 4: Run unit and optional integration tests**

Run:

```powershell
cargo test -p forge-cache-redis
if ($env:FORGE_REDIS_URL) { cargo test -p forge-cache-redis --test redis_cache -- --ignored }
```

Expected: unit tests PASS; integration PASS when configured, otherwise explicit skip.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/adapters/forge-cache-redis
git commit -m "feat: add redis cache adapter"
```

### Task 4: Wire Optional Configuration And Umbrella Features

**Files:**
- Modify: `crates/umbrella/forge/Cargo.toml`
- Modify: `crates/umbrella/forge/src/lib.rs`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `.env.example`
- Modify: `docs/STABILITY.md`
- Test: `crates/umbrella/forge/tests/cache_features.rs`
- Test: `apps/forge-admin/server/src/config.rs`

**Interfaces:**
- Produces umbrella features `cache` and `cache-redis`.
- Produces host config `FORGE_CACHE_DRIVER=none|memory|redis` and
  `FORGE_CACHE_NAMESPACE=forge`.
- Produces optional DI singleton `Arc<forge_cache::Cache>`.

- [x] **Step 1: Write failing feature/config tests**

Compile umbrella with `features = ["cache"]` and `["cache","cache-redis"]`. Test config rejects
`redis` without `FORGE_REDIS_URL` and accepts `none`.

- [x] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge --test cache_features`

Expected: FAIL because umbrella features are absent.

- [x] **Step 3: Implement features and optional binding**

Do not bind a cache when driver is `none`. Bind `Arc<Cache>` only when configured. Keep the
Postgres auth/session path unchanged.

- [x] **Step 4: Run tests to verify pass**

Run:

```powershell
cargo test -p forge --test cache_features
cargo test -p forge-admin-server --bin forge-admin
cargo check -p forge-admin-server
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/umbrella/forge apps/forge-admin/server/Cargo.toml apps/forge-admin/server/src/config.rs apps/forge-admin/server/src/app.rs .env.example docs/STABILITY.md Cargo.lock
git commit -m "feat: wire optional cache capability"
```
