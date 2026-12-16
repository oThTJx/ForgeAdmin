> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Named Seeder Runtime Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Add an ordered, versioned, checksummed seed subsystem and move product setup data onto it.

**Architecture:** `forge-seed` owns seed contracts, registry, runner, and ledger ports. Memory and Postgres implementations record successful outcomes; Postgres takes an advisory lock so concurrent hosts do not run the same pending seed.

**Tech Stack:** Rust 1.85, forge-kernel DI/context, SQLx/Postgres, SHA-256 checksums.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- Seed IDs are stable and unique.
- Version must increase for incompatible behavior changes.
- A changed checksum under an existing version requires `--force`/explicit force mode.
- Failed seed execution records no success.
- Seed execution order is deterministic.
- Postgres seeds are protected by a transaction-scoped advisory lock.
- The advisory lock prevents concurrency but does not make arbitrary seed writes atomic;
  authors must make seeds idempotent and reconcile partial failures.
- No fixture file format or code generator is introduced.

## Review Focus

- Two hosts run the same pending seeder at once.
- A seeder partially writes data and then returns an error, but a success ledger row is recorded.
- A changed seeder silently runs under an unchanged version.
- Duplicate IDs cause registration-order-dependent behavior.
- Disabling seeding still blocks or mutates startup.

These are asserted in Tasks 1-5.

---

### Task 1: Implement Seed Contracts, Registry, And Memory Runner

**Files:**
- Create: `crates/runtime/forge-seed/Cargo.toml`
- Create: `crates/runtime/forge-seed/src/lib.rs`
- Create: `crates/runtime/forge-seed/src/registry.rs`
- Create: `crates/runtime/forge-seed/src/runner.rs`
- Create: `crates/runtime/forge-seed/src/error.rs`
- Modify: `Cargo.toml`
- Test: `crates/runtime/forge-seed/tests/runner.rs`

**Interfaces:**

```rust
pub type SeedFuture<'a, T> =
    Pin<Box<dyn Future<Output = SeedResult<T>> + Send + 'a>>;

pub struct SeedReport {
    pub inserted: u64,
    pub updated: u64,
}

pub trait Seeder: Send + Sync {
    fn id(&self) -> &'static str;
    fn version(&self) -> u64;
    fn order(&self) -> i32;
    fn checksum(&self) -> &str;
    fn run<'a>(&'a self, ctx: &'a SeedContext)
        -> SeedFuture<'a, SeedReport>;
}

#[derive(Clone)]
pub struct SeedContext {
    pub container: forge_kernel::di::Container,
}

pub struct SeedRegistry { /* BTreeMap + stable ordering */ }

pub trait SeedLedger: Send + Sync {
    fn get(&self, id: &str) -> SeedFuture<'_, Option<(u64, String)>>;
    fn record(&self, id: &str, version: u64, checksum: &str) -> SeedFuture<'_, ()>;
}

pub enum SeedRunOutcome {
    Applied(SeedReport),
    AlreadyApplied,
    Skipped { reason: String },
}

impl SeedRegistry {
    pub fn register(&mut self, seeder: Arc<dyn Seeder>) -> Result<(), SeedError>;
    pub fn pending(&self, ledger: &dyn SeedLedger) -> SeedFuture<'_, Vec<String>>;
}

impl SeedRunner {
    pub async fn run_pending(&self, force: bool) -> Result<Vec<SeedRunOutcome>, SeedError>;
    pub async fn run_one(&self, id: &str, force: bool) -> Result<SeedRunOutcome, SeedError>;
}
```

- [x] **Step 1: Write failing runner tests**

Cover order, duplicate ID rejection, applied/pending/run-one/run-all, unchanged skip, changed
checksum rejection without force, force rerun, and an error after a partial write leaving no
success ledger row. Use a recording memory ledger.

- [x] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge-seed --test runner`

Expected: FAIL because the crate and interfaces do not exist.

- [x] **Step 3: Implement the runtime**

Sort by `(order, id)`. Record the ledger only after `Seeder::run` returns `Ok`. Do not use a
global lock in the runtime; locking is a backend concern.

- [x] **Step 4: Run tests to verify pass**

Run: `cargo test -p forge-seed --test runner`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/runtime/forge-seed
git commit -m "feat: add named seeder runtime"
```

### Task 2: Add Postgres Ledger And Advisory Lock

**Files:**
- Create: `crates/runtime/forge-seed/src/postgres.rs`
- Modify: `crates/runtime/forge-seed/Cargo.toml`
- Modify: `crates/runtime/forge-seed/src/lib.rs`
- Test: `crates/runtime/forge-seed/tests/pg_seed.rs`

**Interfaces:**

```rust
pub struct PgSeedStore { /* PgDatabase */ }

impl PgSeedStore {
    pub fn new(db: PgDatabase) -> Self;
    pub async fn ensure_schema(&self) -> SeedResult<()>;
    pub async fn run_locked<T>(
        &self,
        lock_key: i64,
        work: impl for<'a> AsyncFnOnce(&'a PgDatabase) -> SeedResult<T>,
    ) -> SeedResult<T>;
}

impl SeedLedger for PgSeedStore { /* transaction-scoped operations */ }
```

- [x] **Step 1: Write failing Postgres tests**

When `FORGE_DATABASE_URL` is set, start two concurrent pending runs and assert one applies and
one observes `AlreadyApplied`. Force a seeder error and assert no ledger row exists. Change a
checksum and assert failure without force.

- [x] **Step 2: Run test to verify failure**

Run: `if ($env:FORGE_DATABASE_URL) { cargo test -p forge-seed --test pg_seed }`

Expected: FAIL because the Postgres ledger does not exist.

- [x] **Step 3: Implement ledger and lock**

Use `pg_advisory_xact_lock(lock_key)` to serialize pending check, execution, and success insert.
Store `seed_id`, `version`, `checksum`, and `applied_at_unix`. Do not claim that seed writes
using other pool connections join the lock transaction.

- [x] **Step 4: Run test to verify pass**

Run the Postgres seeder test and `cargo test -p forge-seed`.

Expected: PASS; unconfigured Postgres tests skip explicitly.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-seed
git commit -m "feat: add postgres seed ledger"
```

### Task 3: Add Host Migration And Seeder Configuration

**Files:**
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `apps/forge-admin/server/src/migrations.rs`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `.env.example`
- Test: `apps/forge-admin/server/src/config.rs`

**Interfaces:**
- Adds host migration `13-seed-history`.
- Adds `FORGE_RUN_SEEDS=1|0` (product default `1`) and `FORGE_SEED_FORCE=1|0` (default `0`).

- [x] **Step 1: Write failing config tests**

Assert default run mode, explicit disable, invalid booleans, and force without enabled seeding
remaining valid but inert.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --bin forge-admin`

Expected: FAIL because seeder configuration is absent.

- [x] **Step 3: Implement migration and configuration**

Add migration 13 to the frozen host migrator. Parse seed flags without exposing secrets or
changing existing admin password requirements.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge-admin-server --bin forge-admin`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server/Cargo.toml apps/forge-admin/server/src/migrations.rs apps/forge-admin/server/src/config.rs .env.example Cargo.lock
git commit -m "feat: add host seed configuration"
```

### Task 4: Convert Product Seeds And Run After Migrations

**Files:**
- Create: `apps/forge-admin/server/src/database/mod.rs`
- Create: `apps/forge-admin/server/src/database/seeders/mod.rs`
- Create: `apps/forge-admin/server/src/database/seeders/admin.rs`
- Create: `apps/forge-admin/server/src/database/seeders/menus.rs`
- Create: `apps/forge-admin/server/src/database/seeders/samples.rs`
- Modify: `apps/forge-admin/server/src/lib.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Modify: `apps/forge-admin/server/src/seed.rs`
- Test: `apps/forge-admin/server/tests/seed_startup.rs`

**Interfaces:**
- Produces stable IDs:
  - `forge.host.admin`
  - `forge.module.system.menus`
  - `forge.extension.orders.sample`
  - `forge.extension.crm.sample`
- Runs pending seeds after migrations, module startup, and catalog construction.
- `FORGE_RUN_SEEDS=0` skips seeding entirely.
- `lib.rs` exposes `pub mod database` so `main`, `app`, and integration tests share the same
  seeder definitions.
- Produces `database::seeders::product_seed_registry(...) -> Result<SeedRegistry, SeedError>`
  for both `app` and integration tests.

- [x] **Step 1: Write failing startup tests**

Run startup twice with the same database and assert one ledger row per seed, no duplicate admin
user, no duplicate menu row, and unchanged sample counts. Disable seeding and assert no ledger
or seed writes.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --test seed_startup`

Expected: FAIL because product writes are not registered seeds.

- [x] **Step 3: Implement seeders**

Move existing idempotent functions into seeder adapters. Menus depend on catalog; admin depends
on catalog/notifications; samples depend on their DB executors. Register dependencies by
`order`. Expose the registry through the library and call it from `app`.

- [x] **Step 4: Run test to verify pass**

Run:

```powershell
cargo check -p forge-admin-server
if ($env:FORGE_DATABASE_URL) { cargo test -p forge-admin-server --test seed_startup }
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server/src/database apps/forge-admin/server/src/lib.rs apps/forge-admin/server/src/app.rs apps/forge-admin/server/src/seed.rs apps/forge-admin/server/tests/seed_startup.rs
git commit -m "feat: run admin setup through named seeders"
```

### Task 5: Publish Seeder Contract

**Files:**
- Modify: `crates/umbrella/forge/Cargo.toml`
- Modify: `crates/umbrella/forge/src/lib.rs`
- Create: `crates/umbrella/forge/tests/seed_feature.rs`
- Modify: `docs/STABILITY.md`
- Modify: `docs/UPGRADING.md`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Adds umbrella feature `seed`.
- Documents seed IDs, versioning, checksum changes, force mode, and transaction caveats.

- [x] **Step 1: Add feature compile coverage**

Create test target `crates/umbrella/forge/tests/seed_feature.rs` that compiles the `seed`
feature and references `forge::seed::SeedRegistry`.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge --test seed_feature`

Expected: FAIL because the feature does not exist.

- [x] **Step 3: Implement umbrella/documentation surfaces**

Add the feature/re-export and document that seeder writes are idempotent by author contract;
the ledger prevents repeat runs but cannot make an arbitrary partial write transactional.

- [x] **Step 4: Run test to verify pass**

Run: `cargo test -p forge --test seed_feature`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/umbrella/forge/Cargo.toml crates/umbrella/forge/src/lib.rs crates/umbrella/forge/tests/seed_feature.rs docs/STABILITY.md docs/UPGRADING.md CHANGELOG.md Cargo.lock
git commit -m "docs: publish seeder contract"
```
