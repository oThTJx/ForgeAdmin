> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Transactional Events And Audit Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [x]`) syntax for tracking.

**Goal:** Make business writes, audit, and outbox append atomic on Postgres, then publish domain events through a durable relay and host listeners.

**Architecture:** Replace AdminRuntime's memory-only unit of work with an object-safe transaction factory. Implement transactional table writes, execute audit/outbox inserts through the same `forge_data::Transaction`, and run an outbox relay in the existing worker role.

**Tech Stack:** Rust 1.85, SQLx/Postgres, `forge-data::UnitOfWork`/`Transaction`, `forge-events`, Tokio.

**Spec:** [Forge Runtime Completeness And Application Layout Design](../specs/2026-12-02-forge-runtime-completeness-design.md)

## Global Constraints

- Rust MSRV is `1.85`.
- Postgres remains the product source of truth.
- The transaction contains business write + audit + outbox append.
- Outbox append never opens an independent transaction inside an Admin write.
- Delivery is at least once; listeners are idempotent by event ID.
- Existing host migrations `1..11` remain frozen.
- Request-level response idempotency is not re-architected by this plan.
- Worker shutdown is bounded and observable.

## Review Focus

- Audit succeeds on the pool while the business write rolls back.
- Outbox insert succeeds outside the business transaction.
- A listener receives a claimed event after the worker crashes and never sees it again.
- A host listener failure marks the event published.
- A stale claimed event blocks delivery forever.

Each focus has an assertion in Tasks 1-5.

---

### Task 1: Introduce Object-Safe Admin Unit Of Work

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/uow.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `crates/runtime/forge-admin-runtime/Cargo.toml`
- Test: `crates/runtime/forge-admin-runtime/tests/transactional_crud.rs`

**Interfaces:**

```rust
pub type AdminUnitFuture<T> =
    Pin<Box<dyn Future<Output = AdminResult<T>> + Send + 'static>>;

pub trait AdminUnitOfWork: Send + Sync {
    fn begin(&self) -> AdminUnitFuture<Box<dyn forge_data::Transaction + Send>>;
}

impl<P: AdminPolicy> AdminRuntime<P> {
    pub fn with_transaction_factory(
        mut self,
        uow: Arc<dyn AdminUnitOfWork>,
    ) -> Self;

    pub fn with_outbox(
        mut self,
        outbox: Arc<dyn forge_data::OutboxAppender>,
    ) -> AdminResult<Self>;
}
```

- [x] **Step 1: Write failing memory transaction tests**

Use a failing audit and failing outbox appender. Assert the provider record is absent after
either failure. Keep the existing `with_unit_of_work(MemoryDatabase)` compatibility test. Assert
`with_outbox` returns an error when no transaction factory is configured, and succeeds when the
factory is present.

- [x] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge-admin-runtime --test transactional_crud`

Expected: FAIL because the generic factory and rollback semantics do not exist.

- [x] **Step 3: Replace the concrete memory field**

Store `Option<Arc<dyn AdminUnitOfWork>>`. Make `with_unit_of_work(MemoryDatabase)` wrap a
memory factory. Make `with_outbox` fail unless a factory exists. Update
create/update/delete/actions to `begin().await` and pass `tx.as_ref()` to provider, audit, and
outbox operations.

- [x] **Step 4: Run tests to verify pass**

Run: `cargo test -p forge-admin-runtime --test transactional_crud`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime/src/uow.rs crates/runtime/forge-admin-runtime/src/lib.rs crates/runtime/forge-admin-runtime/src/provider.rs crates/runtime/forge-admin-runtime/Cargo.toml crates/runtime/forge-admin-runtime/tests/transactional_crud.rs
git commit -m "feat: add object-safe admin unit of work"
```

### Task 2: Implement Postgres Transactional Providers

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/uow.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/sql.rs`
- Modify: `crates/adapters/forge-data-postgres/src/lib.rs`
- Modify: `crates/adapters/forge-data-postgres/src/outbox.rs`
- Test: `crates/runtime/forge-admin-runtime/tests/pg_table_scope.rs`
- Test: `crates/adapters/forge-data-postgres/tests/pg_outbox.rs`

**Interfaces:**
- Produces `impl AdminUnitOfWork for PgDatabase`.
- Produces `TableResourceProvider::{create_in,update_in,delete_in,update_if_in}` using
  `tx.execute(Statement)`.
- Produces `append_event_in(tx, event)` using `Transaction::execute`.

- [x] **Step 1: Write failing Postgres integration tests**

When `FORGE_DATABASE_URL` is set, begin a transaction, create/update/delete a table row, append
an outbox row, force rollback, and assert both row and event are absent.

- [x] **Step 2: Run tests to verify failure**

Run:

```powershell
if ($env:FORGE_DATABASE_URL) { cargo test -p forge-data-postgres --test pg_outbox }
```

Expected: FAIL because transactional table writes/append are missing.

- [x] **Step 3: Implement statement-based transaction operations**

Reuse the existing insert/update/delete statement builders. For outbox, execute the same
`INSERT ... ON CONFLICT DO NOTHING` through the generic transaction rather than opening a pool
transaction. Keep the pool append helper only for non-transactional callers.

- [x] **Step 4: Run tests to verify pass**

Run the configured Postgres tests plus:

```powershell
cargo test -p forge-admin-runtime
cargo test -p forge-data-postgres
```

Expected: PASS; unconfigured Postgres tests skip explicitly.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime/src/uow.rs crates/runtime/forge-admin-runtime/src/sql.rs crates/adapters/forge-data-postgres/src/lib.rs crates/adapters/forge-data-postgres/src/outbox.rs crates/runtime/forge-admin-runtime/tests/pg_table_scope.rs crates/adapters/forge-data-postgres/tests/pg_outbox.rs
git commit -m "feat: add postgres transactional admin writes"
```

### Task 3: Harden Outbox Claim Recovery

**Files:**
- Modify: `crates/adapters/forge-data-postgres/src/outbox.rs`
- Test: `crates/adapters/forge-data-postgres/tests/pg_outbox.rs`

**Interfaces:**
- Adds schema columns `claimed_at TIMESTAMPTZ` and `claim_expires_at TIMESTAMPTZ`.
- `claim_batch(limit)` also reclaims rows whose claim has expired.

- [x] **Step 1: Write failing stale-claim test**

Claim an event, force its claim expiry into the past, claim again, and assert the same event ID
is returned with an incremented attempt. Assert a live claim is not stolen.

- [x] **Step 2: Run test to verify failure**

Run: `if ($env:FORGE_DATABASE_URL) { cargo test -p forge-data-postgres --test pg_outbox }`

Expected: FAIL because claimed rows never expire.

- [x] **Step 3: Implement claim leases**

Select rows with `status = 'pending' OR (status = 'claimed' AND claim_expires_at <= NOW())`.
Set `claimed_at`, `claim_expires_at = NOW() + lease`, and increment attempt. Add an index for
expired claims. The product migration must use `ALTER TABLE ... ADD COLUMN IF NOT EXISTS` in
addition to the create-table definition so an existing outbox table is upgraded.

- [x] **Step 4: Run test to verify pass**

Run the Postgres outbox test again.

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/adapters/forge-data-postgres/src/outbox.rs crates/adapters/forge-data-postgres/tests/pg_outbox.rs
git commit -m "fix: recover expired outbox claims"
```

### Task 4: Add Event Dispatcher And Relay Loop

**Files:**
- Create: `crates/runtime/forge-events/src/dispatcher.rs`
- Modify: `crates/runtime/forge-events/src/lib.rs`
- Modify: `crates/runtime/forge-events/src/outbox.rs`
- Modify: `crates/runtime/forge-events/Cargo.toml`
- Test: `crates/runtime/forge-events/tests/dispatcher.rs`
- Test: `crates/runtime/forge-events/tests/outbox.rs`

**Interfaces:**

```rust
pub trait EventHandler: Send + Sync {
    fn handle<'a>(&'a self, event: &'a EventEnvelope)
        -> EventFuture<'a, ()>;
}

#[derive(Default, Clone)]
pub struct EventDispatcher { /* topic -> handlers */ }

impl EventDispatcher {
    pub fn subscribe(&mut self, topic: impl Into<String>, handler: Arc<dyn EventHandler>);
}

impl EventPublisher for EventDispatcher { /* exact-topic fanout */ }

impl<S, P> OutboxRelay<S, P> {
    pub async fn run_forever(
        &self,
        batch: usize,
        idle: Duration,
        cancel: forge_kernel::core::Cancellation,
    );
}
```

- [x] **Step 1: Write failing dispatcher/relay tests**

Cover exact-topic delivery, no-listener success, intentional duplicate subscription receiving
the event twice, one handler failure propagating, retryable failure, cancellation on shutdown,
and no busy loop when the batch is empty.

- [x] **Step 2: Run tests to verify failure**

Run: `cargo test -p forge-events --test dispatcher --test outbox`

Expected: FAIL because the dispatcher and relay loop do not exist.

- [x] **Step 3: Implement dispatcher and relay**

Keep topic matching exact. A publisher returns the first handler error after all handlers have
been attempted, leaving the event pending for at-least-once retry. Use cancellation-aware sleep.

- [x] **Step 4: Run tests to verify pass**

Run: `cargo test -p forge-events --test dispatcher --test outbox`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-events/src/dispatcher.rs crates/runtime/forge-events/src/lib.rs crates/runtime/forge-events/src/outbox.rs crates/runtime/forge-events/Cargo.toml crates/runtime/forge-events/tests/dispatcher.rs crates/runtime/forge-events/tests/outbox.rs Cargo.lock
git commit -m "feat: add event dispatcher and relay loop"
```

### Task 5: Wire Product Outbox, Migration, And Worker Relay

**Files:**
- Modify: `apps/forge-admin/server/Cargo.toml`
- Modify: `apps/forge-admin/server/src/migrations.rs`
- Modify: `apps/forge-admin/server/src/app.rs`
- Modify: `apps/forge-admin/server/src/runtime.rs`
- Modify: `apps/forge-admin/server/src/config.rs`
- Modify: `.env.example`
- Test: `apps/forge-admin/server/tests/transactional_events.rs`

**Interfaces:**
- Adds host migration `12-transactional-outbox`.
- Configures `AdminRuntime::with_transaction_factory(Arc::new(db.clone()))` and
  `with_outbox(Arc<OutboxAppenderAdapter<PgOutboxStore>>)?`.
- Worker role starts both job worker and outbox relay.
- `FORGE_EVENT_RELAY_BATCH=100` with a positive-value default.

- [x] **Step 1: Write failing host wiring tests**

When Postgres is configured, create an order through AdminRuntime, force publisher failure, and
assert the order is absent. Publish successfully and assert one event is marked published.
Assert `FORGE_EVENT_RELAY_BATCH=0` fails config parsing.

- [x] **Step 2: Run test to verify failure**

Run: `cargo test -p forge-admin-server --test transactional_events`

Expected: FAIL because the host does not mount migration 12 or relay.

- [x] **Step 3: Implement product wiring**

Add the outbox create/alter schema migration, construct `PgOutboxStore`, pass the appender to
AdminRuntime with error propagation, register a tracing default listener, and start
`OutboxRelay::run_forever` under the worker role with the same cancellation mechanism as jobs.

- [x] **Step 4: Run tests to verify pass**

Run:

```powershell
cargo check -p forge-admin-server
if ($env:FORGE_DATABASE_URL) { cargo test -p forge-admin-server --test transactional_events }
```

Expected: PASS; integration test is an explicit skip without Postgres.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin/server/Cargo.toml apps/forge-admin/server/src/migrations.rs apps/forge-admin/server/src/app.rs apps/forge-admin/server/src/runtime.rs apps/forge-admin/server/src/config.rs apps/forge-admin/server/tests/transactional_events.rs .env.example Cargo.lock
git commit -m "feat: wire transactional events into admin host"
```
