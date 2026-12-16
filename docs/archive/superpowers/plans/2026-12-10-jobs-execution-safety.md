> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Jobs Execution Safety Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make job scheduling durable and make every delivery crash-safe and
lease-fenced, so a stopped scheduler cannot lose a period, a killed worker
cannot lose a job, and a poison handler cannot be re-delivered forever.

**Architecture:** Postgres remains the single authority. Schedules store a
durable `next_fire_at`; a replica claims due rows with `FOR UPDATE SKIP
LOCKED` plus a lease, enqueues with a deterministic `unique_key`, then advances
`next_fire_at`. Jobs claim with a generated `lease_token` and an incremented
`deliveries` counter; every mutation is token-fenced. `max_deliveries` turns a
crash loop into a dead letter. Memory/File mirror the same semantics for tests
and single-process profiles.

**Tech Stack:** Rust 1.88, Tokio, SQLx/PostgreSQL, `jiff`, `serde`,
`forge-jobs` + `forge-module-task`, Axum Admin routes, React types.

**Spec:** `docs/superpowers/specs/2026-12-10-jobs-reliability-design.md`

## Global Constraints

- At-least-once execution; handlers must be idempotent. Do not claim
  exactly-once business effects.
- Postgres is authoritative. Do not add Redis/Kafka or a second queue.
- `Module / Bundle / Profile / Seam / Contribution` vocabulary stays unchanged.
- Do not add host assembly free functions; use the existing wiring modules.
- Migrations are append-only. Host versions 1–24 are frozen; add 25 and 26,
  and update the host-ledger assertion to end at 26.
- No dual scheduler path: the old `matches_at` + fire-ledger path is removed in
  the same merge that introduces `next_fire_at`.
- Every task starts with a failing test, then implementation, then a focused
  test run. Keep the suite green between tasks.
- Do not commit unless the human partner explicitly authorizes commits.
- Do not print database URLs or secrets in test output.
- Metric labels stay bounded: registered job names only; unknown → `unknown`.
- **Breaking semantic:** `unique_key` now covers active jobs (`pending` or
  `running`); `dedupe_running=false` no longer permits a second active job with
  the same key. Document this in `CHANGELOG.md`, `docs/UPGRADING.md`, and
  `docs/STABILITY.md`; do not ship it silently.

## Review Focus (the whole branch)

1. **Crash after claim, before complete:** the job is reclaimed after lease
   expiry; `deliveries` becomes 2; nothing is lost.
2. **Stale worker after reclaim:** `complete/abandon/renew` return
   `LeaseLost`; the new claim is not deleted and no success is recorded.
3. **Poison handler:** after `max_deliveries`, the job is dead-lettered before
   the handler runs; exactly one dead-letter row exists.
4. **Scheduler downtime:** stopping across several cron periods produces one
   catch-up fire after restart, not a burst of every missed minute.
5. **Two scheduler replicas:** one `(schedule, fire_at)` fires once; a failed
   enqueue releases the lease and retries without advancing `next_fire_at`.
6. **Upgrade:** existing running jobs and schedules are backfilled safely; no
   duplicate pending rows; no fire-ledger references remain.

## Review Resolutions (2026-12-10)

These are mandatory implementation decisions from the spec/plan review:

1. `unique_key` is **active-scoped**; `dedupe_running=false` must not insert a
   second active job. Update `running_unique_job_allows_new_pending_by_default`
   to assert `AlreadyPending`.
2. Every future-advance uses `next_after(now + 60)`. Add
   `refire_prevention_when_next_after_is_current_minute` to Task 7.
3. Migration backfills active leases to `running` and expired/null leases to
   `pending`; claim covers both. Add the rollback probe in Task 3.
4. Heartbeat immediate aborts only on `LeaseLost`; transient renew errors retry
   until the lease deadline (Task 4 test).
5. `mark_fired`/`release_due` require an unexpired lease; add
   `mark_fired_after_schedule_lease_expiry_is_rejected` in Task 6.
6. Enqueue resets `deliveries=0`; active-id re-enqueue preserves the claim
   (Task 2 tests).

## Risks

| Risk | Likelihood | Mitigation |
|---|---|---|
| Trait change ripples through tests/fakes | High | Task 2 updates `JobQueue`, Memory/File, worker, `CountingQueue`, and all tests together; run the full `forge-jobs` suite |
| Pg SQL claim/fence bug | Medium | Task 3 adds ignored PG tests and keeps the existing lease tests; no production claim without token |
| Migration bricks an existing DB | Medium | Additive columns first; backfill `status`; rebuild the unique index in migration 25; verify on disposable PG |
| Migration 25 index build blocks writes | Medium | `DROP/CREATE INDEX` is not concurrent inside the ledger transaction; schedule a maintenance window and run the disposable-PG rehearsal |
| Scheduler upgrade fires old schedules | Medium | Migration defaults `next_fire_at = NOW()`; `ensure_next_fire(now)` moves existing rows to `next_after(now + 60)` before the scheduler starts |
| Catch-up storm | Medium | `claim_due(limit=50)` + `catch_up_once`; `skip` for noisy schedules |
| Lost lease during long handler | Low | Heartbeat cancels the child token; handler may still side-effect, so idempotency remains required |
| Rolling deploy across migration 26 | Medium | Stop the scheduler before 26; the old binary cannot query the dropped fire ledger |
| 366-day minute scan is CPU-heavy for yearly crons | Low | Task 7 runs once per tick per due schedule; if it shows up, add a calendar-aware `next_after` as a follow-up (not in Plan A) |

## Open Questions

None. Migration number 25/26 is reserved by this plan; if another branch lands a
host migration first, renumber both and update the ledger assertion.

## File Map

| File | Responsibility |
|---|---|
| `crates/runtime/forge-jobs/src/queue.rs` | Claim types, envelope delivery fields, Memory/File claim + fence, trait |
| `crates/runtime/forge-jobs/src/job.rs` | `max_deliveries` policy |
| `crates/runtime/forge-jobs/src/error.rs` | `LeaseLost` |
| `crates/runtime/forge-jobs/src/worker.rs` | Claim use, delivery cap, lease-lost, heartbeat cancellation |
| `crates/runtime/forge-jobs/src/postgres.rs` | Pg claim/fence SQL, delivery counter, dead-letter transaction |
| `crates/runtime/forge-jobs/src/lib.rs` | Re-exports |
| `crates/runtime/forge-jobs/src/schedule.rs` | `ScheduleSpec`/`MisfirePolicy`/`next_after` contract |
| `crates/runtime/forge-jobs/tests/*` | Memory/File/Pg claim and delivery tests |
| `crates/modules/forge-module-task/src/schedules.rs` | `DueSchedule`/`ScheduleStore`, Memory store |
| `crates/modules/forge-module-task/src/pg_schedules.rs` | Pg due/lease/fire SQL |
| `crates/modules/forge-module-task/src/routes.rs` | Admin next-run/error projection, schedule input |
| `apps/forge-admin/server/src/runtime.rs` | Durable scheduler tick |
| `apps/forge-admin/server/src/database/migrations.rs` | Host migrations 25/26 |
| `apps/forge-admin/server/src/wiring/jobs.rs` | `ensure_next_fire` before scheduler start |
| `apps/forge-admin/server/src/worker_host.rs` | Worker metrics/outcomes for new variants |
| `docs/ops/DASHBOARDS.md`, `docs/ops/RUNBOOKS.md`, `CHANGELOG.md` | Operator-facing semantics |

---

### Task 1: Add Claim, Delivery, and Max-Delivery Contracts

**Files:**
- Modify: `crates/runtime/forge-jobs/src/queue.rs`
- Modify: `crates/runtime/forge-jobs/src/job.rs`
- Modify: `crates/runtime/forge-jobs/src/error.rs`
- Modify: `crates/runtime/forge-jobs/src/lib.rs`
- Test: `crates/runtime/forge-jobs/tests/claim_contract.rs` (new)

**Interfaces:**

```rust
pub struct Claim {
    pub job_id: String,
    pub lease_token: String,
}

pub struct ClaimedJob {
    pub envelope: JobEnvelope,
    pub claim: Claim,
    pub deliveries: u32,
}

impl JobEnvelope {
    #[serde(default)] pub deliveries: u32,
    #[serde(default)] pub schedule_id: Option<String>,
}

impl JobDefinition {
    pub max_deliveries: Option<u32>,
    pub fn max_deliveries(mut self, n: u32) -> Self;
    pub fn effective_max_deliveries(&self) -> u32;
}

pub enum JobOutcome {
    Succeeded,
    Failed { message: String },
    DeadLettered { message: String },
    Cancelled,
    LeaseLost,
    Denied { reason: &'static str },
}
```

- [ ] Write `claim_contract.rs`:
  - `deliveries_defaults_to_zero_when_deserializing_old_json`
  - `max_deliveries_defaults_to_attempts_plus_two`
  - `max_deliveries_builder_overrides_default`
  - `claim_and_claimed_job_are_send_and_clone`
- [ ] Run `cargo test -p forge-jobs --features postgres --test claim_contract`; expect a compile failure because the types do not exist.
- [ ] Implement the types and fields. `JobDefinition::new` keeps `max_deliveries: None`; `effective_max_deliveries()` returns `max_deliveries.unwrap_or(max_attempts.saturating_add(2).max(2))`.
- [ ] `max_deliveries(0)` is clamped to 1 in the builder; a zero cap would dead-letter every delivery.
- [ ] `JobEnvelope::new` initializes `deliveries: 0`/`schedule_id: None`; `next_attempt` copies both fields.
- [ ] Add `JobError::LeaseLost` and `From`/display text `"lease lost"`.
- [ ] Export `Claim`, `ClaimedJob`, and the new outcome variants from `lib.rs`.
- [ ] Re-run the focused test; then `cargo test -p forge-jobs --features postgres`.
- [ ] Do not change the `JobQueue` trait in this task; the next task migrates all adapters together.

### Task 2: Migrate All Queue Adapters and Worker to Claim Tokens

**Files:**
- Modify: `crates/runtime/forge-jobs/src/queue.rs`
- Modify: `crates/runtime/forge-jobs/src/postgres.rs`
- Modify: `crates/runtime/forge-jobs/src/worker.rs`
- Modify: `apps/forge-admin/server/src/worker_host.rs` (match new outcome variants)
- Modify: `crates/contracts/forge-contracts/src/jobs/enqueue.rs` (doc comment only)
- Modify: `crates/modules/forge-module-worker/tests/worker_runtime.rs`
- Modify: `crates/testing/forge-conformance/src/jobs.rs`
- Modify: `crates/testing/forge-bench/src/lib.rs`
- Modify: `crates/testing/forge-bench/tests/reliability.rs`
- Modify: `crates/testing/forge-bench/benches/jobs.rs`
- Modify: `crates/runtime/forge-jobs/tests/{queue_trait,queue_lease,unique_jobs,job_recovery,priority_delay,pg_job_queue,pg_unique_jobs}.rs`

**Interfaces:**

```rust
pub trait JobQueue: Send + Sync {
    fn dequeue(&self) -> JobQueueFuture<'_, Option<ClaimedJob>>;
    fn renew<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()>;
    fn complete<'a>(&'a self, claim: &'a Claim) -> JobQueueFuture<'a, ()>;
    fn abandon<'a>(&'a self, claim: Claim, retry: bool, error: &'a str)
        -> JobQueueFuture<'a, ()>;
}
```

- [ ] Add failing Memory/File tests in `queue_lease.rs`:
  - `dequeue_increments_deliveries_and_returns_a_token`
  - `stale_complete_returns_lease_lost`
  - `stale_abandon_returns_lease_lost`
  - `stale_renew_returns_lease_lost`
  - `abandon_retries_with_a_new_lease_token`
- [ ] Add ignored Pg tests in `pg_job_queue.rs`:
  - `pg_claim_token_fences_stale_complete`
  - `pg_delivery_counter_increments_on_reclaim`
- [ ] Run the focused tests; expect compile errors.
- [ ] Do not keep silent-success defaults for fencing: `renew/complete/abandon` default to `Err(JobError::LeaseLost)` unless an adapter overrides them.
- [ ] Memory `QueuedJob` gains `lease_token: Option<String>`. `dequeue` sets a fresh `Uuid`, sets `envelope.deliveries += 1`, and returns `ClaimedJob`.
- [ ] Memory `complete/renew/abandon` compare `claim.lease_token` with the stored token and `renew` rejects an expired lease; mismatch/expired → `JobError::LeaseLost`. `complete` removes only the matching row. `abandon(retry=false)` moves the row to dead letters; `abandon(retry=true)` calls `next_attempt()`, preserves `deliveries`, sets `available_at = now + retry_backoff_secs(next_attempt)`, and clears the token.
- [ ] File queue persists `lease_token`/`deliveries` through the same `QueuedJob` JSON; reopen reclaims only after lease expiry; stale token → `LeaseLost`.
- [ ] Pg `SCHEMA_SQL` adds `deliveries`, `lease_token`, `schedule_id`, `last_error`, `last_failed_at`; the unique index becomes `WHERE status IN ('pending','running') AND unique_key IS NOT NULL`.
- [ ] Pg `dequeue` uses one `WITH candidate AS (SELECT ... FOR UPDATE SKIP LOCKED) UPDATE ... SET status='running', locked_until=..., lease_token=$token, deliveries=deliveries+1 RETURNING *`.
- [ ] Candidate predicate includes both `(status='pending' AND available_at <= NOW())` and `(status='running' AND locked_until < NOW())`; otherwise expired running jobs are stranded.
- [ ] Pg `renew/complete/abandon` use `WHERE id=$1 AND lease_token=$2`; `renew` additionally requires `locked_until > NOW()`. 0 rows → `JobError::LeaseLost`. `abandon(retry=false)` inserts into `forge_jobs_dead` and deletes the queue row in one transaction; `retry=true` sets `status='pending'`, `attempt=attempt+1`, `available_at=backoff`, clears token/lease.
- [ ] `enqueue_with` writes `status='pending'`, `lease_token=NULL`; uniqueness checks active `status IN ('pending','running')`, so `dedupe_running=false` no longer inserts a second active job with the same key. Rename `running_unique_job_allows_new_pending_by_default` to `running_unique_job_blocks_new_pending` and assert `AlreadyPending`.
- [ ] Update the `EnqueueOptions::dedupe_running` doc comment: active-key uniqueness is unconditional; the field is retained for compatibility.
- [ ] Update `EnqueueResult::AlreadyPending` docs to state that it covers a matching pending **or running** job.
- [ ] Map `deliveries`/`schedule_id` into the insert and back into `JobEnvelope`; `ON CONFLICT (id)` preserves `deliveries` and refuses to overwrite an active claim.
- [ ] Enqueue always resets `deliveries` to 0; only dequeue increments it. Do not trust a caller-supplied value.
- [ ] `requeue_dead_letter` is the only path that resets `deliveries=0` and `attempt=0`.
- [ ] Add `reenqueue_of_active_id_is_deduped_and_does_not_steal_the_claim` (Memory + ignored Pg): second enqueue returns `AlreadyPending`; the original token still owns `complete`.
- [ ] Add `enqueue_with_deliveries_is_reset` (Memory/File/Pg): an envelope carrying `deliveries=7` is stored/claimed as 1, not 8.
- [ ] Update `stats` for `status='running'` and delayed `available_at`; keep the existing field names.
- [ ] Keep `len()` as "outstanding jobs" (pending + running), not only pending; admin/backlog callers must not see a running job disappear.
- [ ] Mechanical worker migration:
  - `dequeue()` now yields `ClaimedJob`; destructure `envelope`, `claim`, `deliveries`.
  - All `complete/abandon/renew` calls take `&claim` / `claim`.
  - `record_failure(claim, def, message)` calls `abandon(claim, retry, message)`; the queue increments `attempt` itself, so remove `envelope.next_attempt()` from the worker.
  - `JobOutcome::Denied` path abandons with `retry=false` using the claim.
- [ ] Update `CountingQueue`, conformance/bench call sites, and every test that calls `complete(&id)`/`renew(&id)`/`abandon(envelope, ...)`.
- [ ] Add `DeadLettered`/`LeaseLost` arms to the `worker_host.rs` outcome match so the app compiles before Task 4 refines the metrics.
- [ ] Run `cargo test -p forge-jobs --features postgres` and `cargo test -p forge-admin-server --lib`.

### Task 3: Host Migration 25 for Claim Fencing

**Files:**
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Modify: `apps/forge-admin/server/src/database/migrations.rs` tests
- Test: ignored `db_tests` migration probe

**Migration 25 (`jobs-claim-fencing`):**

```sql
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS deliveries INT NOT NULL DEFAULT 0;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS lease_token TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS schedule_id TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS last_error TEXT;
ALTER TABLE forge_jobs ADD COLUMN IF NOT EXISTS last_failed_at TIMESTAMPTZ;
UPDATE forge_jobs SET status = 'running' WHERE locked_until > NOW();
UPDATE forge_jobs
SET status = 'pending', locked_until = NULL, lease_token = NULL
WHERE status = 'running' AND (locked_until IS NULL OR locked_until <= NOW());
DO $$
BEGIN
  IF EXISTS (
    SELECT 1 FROM forge_jobs
    WHERE status IN ('pending','running') AND unique_key IS NOT NULL
    GROUP BY unique_key HAVING COUNT(*) > 1
  ) THEN
    RAISE EXCEPTION 'duplicate active unique_key; resolve before migration 25';
  END IF;
END $$;
DROP INDEX IF EXISTS forge_jobs_unique_pending_idx;
CREATE UNIQUE INDEX IF NOT EXISTS forge_jobs_unique_pending_idx
  ON forge_jobs (unique_key)
  WHERE status IN ('pending','running') AND unique_key IS NOT NULL;
CREATE INDEX IF NOT EXISTS forge_jobs_claim_priority_idx
  ON forge_jobs (priority DESC, available_at, created_at)
  WHERE status = 'pending';
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS deliveries INT NOT NULL DEFAULT 0;
ALTER TABLE forge_jobs_dead ADD COLUMN IF NOT EXISTS enqueued_at TIMESTAMPTZ;
```

- [ ] Append `Migration::new(25, "jobs-claim-fencing", JOBS_CLAIM_FENCING_SQL)`.
- [ ] Update the host-ledger test to end at 25/name `jobs-claim-fencing`; keep the 23/24 frozen assertions.
- [ ] Add ignored `jobs_claim_fencing_migration_applies` probe: columns exist, unique index has no `locked_until` predicate, duplicate guard is present.
- [ ] Add ignored `expired_running_is_reclaimed_after_migration_backfill`: seed a `running` row with `locked_until <= NOW()` and a running row with `locked_until > NOW()`; migration must yield pending and running respectively.
- [ ] Run `cargo test -p forge-admin-server --lib database::migrations::tests`.

### Task 4: Worker Delivery Cap and Lease-Lost Outcome

**Files:**
- Modify: `crates/runtime/forge-jobs/src/worker.rs`
- Test: `crates/runtime/forge-jobs/tests/delivery_cap.rs` (new)
- Test: `crates/runtime/forge-jobs/tests/lease_lost.rs` (new)

**Behavior:**

- `claimed.deliveries > registered.def.effective_max_deliveries()` → before handler, `abandon(claim, false, "max deliveries exceeded")`, return `JobOutcome::DeadLettered`.
- `complete` returning `LeaseLost` → `JobOutcome::LeaseLost`; never report success.
- Heartbeat renewal failure sets an `Arc<AtomicBool>` and cancels the job's child `Cancellation`. If the handler still returns `Ok`, return `LeaseLost` instead of `complete`.
- `LeaseLost` does not increment `attempt`; the reclaiming worker owns the next attempt.

- [ ] `delivery_cap.rs`:
  - `max_deliveries_dead_letters_before_handler`: Memory queue with 1ms lease; claim/reclaim `effective_max_deliveries()+1` times; then `worker.run_once`; assert `DeadLettered`, handler invocation count 0, one dead letter.
- [ ] `lease_lost.rs`:
  - `complete_after_reclaim_is_reported_as_lease_lost`: slow handler; short lease; second claim; worker outcome `LeaseLost`; queue still has the second claim.
  - `transient_renew_error_does_not_abort_before_lease_deadline`: queue returns `JobError::Message("db unavailable")` twice, then succeeds; handler completes normally.
  - `heartbeat_failure_aborts_a_handler_that_ignores_cancellation`: test queue whose `renew` returns `LeaseLost`; handler sleeps forever and ignores `ctx.execution.cancellation`; assert the worker returns `LeaseLost` promptly (select/drop), not after the sleep.
- [ ] Implement the checks and the `Heartbeat` lost notification. `JobError::LeaseLost` is immediate; other renew errors retry until the lease deadline, then notify. Wrap the handler future in `tokio::select!` against the lost notification (and the existing timeout); on loss, drop the handler and return `LeaseLost`. Keep panic containment ordering: timeout/panic → `record_failure(claim, ...)`; lease lost → no failure write.
- [ ] Update `worker_host.rs` outcome match for `DeadLettered`/`LeaseLost` metrics.
- [ ] Run `cargo test -p forge-jobs --features postgres`; then `cargo test -p forge-admin-server --lib`.

### Task 5: Schedule Contract and Memory Store

**Files:**
- Modify: `crates/runtime/forge-jobs/src/schedule.rs`
- Modify: `crates/runtime/forge-jobs/src/lib.rs`
- Modify: `crates/modules/forge-module-task/src/schedules.rs`
- Modify: `crates/modules/forge-module-task/src/lib.rs`
- Test: `crates/runtime/forge-jobs/src/schedule.rs` (`#[cfg(test)]`)
- Test: `crates/modules/forge-module-task/src/schedules.rs` (`#[cfg(test)]`)

**Interfaces:**

`ScheduleSpec`/`MisfirePolicy` live in `forge-jobs/src/schedule.rs`; the
`ScheduleStore`/`DueSchedule` types below live in `forge-module-task`.

```rust
pub enum MisfirePolicy { CatchUpOnce, Skip }

pub struct ScheduleSpec {
    // existing...
    pub priority: i32,
    pub misfire_policy: MisfirePolicy,
    pub next_fire_at_unix: Option<u64>,
    pub last_fire_at_unix: Option<u64>,
    pub last_error: Option<String>,
}

pub struct DueSchedule {
    pub spec: ScheduleSpec,
    pub fire_at_unix: u64,
    pub lease_token: String,
}

pub trait ScheduleStore {
    // existing list/get/save/delete
    fn claim_due(&self, now: u64, limit: usize) -> ScheduleFuture<'_, Vec<DueSchedule>>;
    fn mark_fired(&self, id: &str, token: &str, fire_at: u64, next_fire: u64)
        -> ScheduleFuture<'_, ()>;
    fn release_due(&self, id: &str, token: &str) -> ScheduleFuture<'_, ()>;
    fn record_error(&self, id: &str, message: &str) -> ScheduleFuture<'_, ()>;
}
```

- [ ] Add failing tests:
  - `save_computes_next_fire_at_when_absent`
  - `claim_due_orders_by_next_fire_and_honors_limit`
  - `claim_due_skips_leased_schedules`
  - `mark_fired_advances_next_fire_and_clears_lease`
  - `release_due_allows_same_minute_retry`
  - `stale_mark_fired_is_rejected` (returns `Err("lease_lost")`)
- [ ] Implement `MisfirePolicy` serde (`catch_up_once`/`skip`), `priority` default 0, and `next_fire_at_unix`/`last_*` with `#[serde(default)]`.
- [ ] Implement `MemoryScheduleStore` due claiming with an internal `leases: Mutex<HashMap<String, (u64, String)>>`; lease 60s; `mark_fired` verifies id+token and an unexpired lease, updates `next_fire_at_unix`, `last_fire_at_unix`, clears lease and `last_error`; `release_due` clears only matching token; `record_error` sets `last_error`.
- [ ] Trait defaults: `claim_due`/`mark_fired`/`release_due`/`record_error` return `Err("schedule_*_unsupported")`; never silently mark success or silently never fire on a store that did not implement the contract.
- [ ] `save` computes `next_fire_at_unix` with `ScheduleSpec::next_after(now.saturating_add(60))` only when absent; preserve an explicit future value. A definition change (cron/timezone/enabled) clears `lease_token`/`leased_until` and recomputes next fire, so an in-flight old fire cannot overwrite the new definition.
- [ ] Update every `ScheduleSpec { ... }` literal for the new fields:
  `crates/runtime/forge-jobs/src/schedule.rs`,
  `crates/runtime/forge-jobs/tests/schedule_timezone.rs`,
  `crates/modules/forge-module-task/src/{schedules,routes,pg_schedules}.rs`,
  `crates/modules/forge-module-task/tests/schedule_ops.rs`,
  `apps/forge-admin/server/src/{runtime,wiring/jobs}.rs`.
- [ ] Remove `try_claim_fire/release_fire/prune_fires` from the trait and Memory impl.
- [ ] Run `cargo test -p forge-module-task --lib`.

### Task 6: Pg Schedule Store and Migration 26

**Files:**
- Modify: `crates/modules/forge-module-task/src/pg_schedules.rs`
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Modify: `apps/forge-admin/server/src/wiring/jobs.rs`
- Test: `crates/modules/forge-module-task/src/pg_schedules.rs` (`#[ignore]` tests)

**Migration 26 (`jobs-durable-schedules`):**

```sql
ALTER TABLE forge_job_schedules
  ADD COLUMN IF NOT EXISTS next_fire_at TIMESTAMPTZ NOT NULL DEFAULT NOW();
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS leased_until TIMESTAMPTZ;
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS lease_token TEXT;
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS last_fire_at TIMESTAMPTZ;
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS last_error TEXT;
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS last_error_at TIMESTAMPTZ;
ALTER TABLE forge_job_schedules
  ADD COLUMN IF NOT EXISTS misfire_policy TEXT NOT NULL DEFAULT 'catch_up_once';
ALTER TABLE forge_job_schedules ADD COLUMN IF NOT EXISTS priority INT NOT NULL DEFAULT 0;
CREATE INDEX IF NOT EXISTS forge_job_schedules_due_idx
  ON forge_job_schedules (next_fire_at) WHERE enabled;
DROP TABLE IF EXISTS forge_job_schedule_fires;
```

- [ ] Update the host-ledger test to end at 26/name `jobs-durable-schedules`.
- [ ] Add `PgScheduleStore::ensure_next_fire(now)`: for rows where `next_fire_at <= NOW()` and `last_fire_at IS NULL`, compute `next_after(now.saturating_add(60))` in Rust and update; call it from `wiring/jobs.rs` immediately after constructing the store, before the first `list()` and before `start_scheduler`.
- [ ] Implement `claim_due` with `FOR UPDATE SKIP LOCKED` and `leased_until = NOW() + 60s`; return the same token for the batch.
- [ ] Implement `mark_fired`/`release_due`/`record_error` with token-fenced updates; `mark_fired`/`release_due` also require `leased_until > NOW()`; `mark_fired` clears `last_error`/`last_error_at`; 0 rows → `Err("lease_lost")`.
- [ ] `save` writes `next_fire_at` (explicit or computed), `priority`, `misfire_policy`; `get/list` include the new fields. A definition change clears the lease and makes an old `mark_fired` token fail.
- [ ] Remove `FIRE_LEDGER_SCHEMA_SQL` and `try_claim_fire/release_fire/prune_fires`; keep frozen migration 9 (it is dropped by 26).
- [ ] Add ignored tests:
  - `pg_claim_due_is_exclusive_across_replicas`
  - `pg_mark_fired_advances_and_clears_lease`
  - `pg_mark_fired_after_lease_expiry_is_rejected`
  - `pg_release_due_allows_retry`
- [ ] Run `cargo test -p forge-module-task --lib`; with a disposable PG run the ignored tests.

### Task 7: Replace the Scheduler Tick

**Files:**
- Modify: `apps/forge-admin/server/src/runtime.rs`
- Test: `apps/forge-admin/server/src/runtime.rs` (`mod scheduler_tests`)

**Tick algorithm:**

1. `claim_due(now, 50)`.
2. For each due: compute `next = spec.next_after(now.saturating_add(60))`; if `None`, `release_due` + `record_error`. Do not call `next_after(now)` — it is at-or-after and can return the current minute, causing a refire.
3. `misfire_policy=Skip` and `now - fire_at > 60` → `mark_fired(next)` without enqueue; record `misfire skipped`.
4. `enqueue_with(envelope, options)` with `unique_key = schedule:{id}:{fire_at}`,
   `dedupe_running()`, and `priority`.
5. `Enqueued`/`AlreadyPending` → `mark_fired`; error → `release_due` + `record_error` + Admin failure.
6. If `next_after` cannot compute, `record_error` and advance `next_fire_at` by 60s instead of hot-looping every tick.
7. No `matches_at`, no fire-ledger prune.

- [ ] Rewrite `scheduler_tests`:
  - `one_tick_fires_each_due_schedule_once`
  - `second_tick_in_the_same_second_does_not_double_fire`
  - `refire_prevention_when_next_after_is_current_minute`
  - `scheduler_down_for_three_minutes_catches_up_once`
  - `skip_policy_does_not_fire_overdue_schedule`
  - `enqueue_failure_releases_claim_and_preserves_next_fire`
  - `invalid_cron_records_error_and_defers_by_one_minute`
  - `two_replicas_do_not_claim_the_same_due_schedule`
- [ ] Add a `FailingOnceQueue` test double in the test module only; implement the new trait methods and fail the first enqueue.
- [ ] Implement the tick; keep `start_scheduler` signature and 15s interval.
- [ ] Run `cargo test -p forge-admin-server --lib scheduler_tests`; then full `--lib`.

### Task 8: Admin Next-Run and Schedule Surface

**Files:**
- Modify: `crates/modules/forge-module-task/src/routes.rs`
- Modify: `apps/forge-admin/web/src/core/platform/types.ts` (only if a field is required)
- Test: `crates/modules/forge-module-task/src/routes.rs` (`#[cfg(test)]`)

**Behavior:**

- `GET /admin/jobs` maps `next_run_unix` from `ScheduleSpec.next_fire_at_unix`, not `next_after(now)`.
- `GET /admin/jobs/schedules/preview` searches up to 366 days from `now + 60`, not 7; still returns `null` for no occurrence.
- Schedule create/update accepts `priority` (default 0) and `misfire_policy` (default `catch_up_once`); validates priority range `-1000..=1000`.
- Schedule list includes `last_fire_at_unix` and `last_error`; no new required UI field.
- Server-owned fields (`next_fire_at_unix`, `last_fire_at_unix`, `last_error`) are ignored on input and recomputed by `save`.
- `create_schedule` rejects an existing `id` with `409 Conflict`; `update_schedule` requires an existing row. This closes the current upsert-overwrite path.

- [ ] Add pure test `schedule_json_uses_persisted_next_run` (extract `fn schedule_json(spec: &ScheduleSpec) -> Value`).
- [ ] Add `schedule_input_rejects_priority_out_of_range`.
- [ ] Add `create_schedule_rejects_duplicate_id` and keep `schedule_creation_requires_the_job_permission` green.
- [ ] `update_schedule` sets `next_fire_at_unix = None` when `cron`, `timezone`, or `enabled` changes, so `save` recomputes it; an explicit future value is preserved only when the schedule definition is unchanged.
- [ ] Implement the mapping and validation; update the web type with optional `priority`/`misfire_policy` only if TypeScript complains.
- [ ] Run `cargo test -p forge-module-task --lib`, `cargo test -p forge-admin-server --lib`, and `node scripts/check-admin-frontends.mjs` only if web types changed.

### Task 9: Observability, Docs, and Final Gates

**Files:**
- Modify: `apps/forge-admin/server/src/worker_host.rs`
- Modify: `docs/ops/DASHBOARDS.md`
- Modify: `docs/ops/RUNBOOKS.md`
- Modify: `docs/CONFIGURATION.md` (only if a new env is added; none in this plan)
- Modify: `docs/UPGRADING.md` and `docs/STABILITY.md` (active-key breaking change)
- Modify: `CHANGELOG.md`
- Modify: `docs/superpowers/README.md`

**Behavior:**

- Domain events: `job/dead_lettered`, `job/lease_lost`, `schedule/fired`, `schedule/misfire_skipped`, `schedule/error`.
- Logs include `job_id`, `name`, `attempt`, `deliveries`, `lease_lost`, `schedule_id`.
- Dashboard: add delivery-cap/dead-letter/lease-lost panels and scheduler lag.
- Runbook: explain `lease_token`/`LeaseLost`, catch-up policy, and that schedule enqueue failure keeps `next_fire_at`.

- [ ] Add the outcome events and logs.
- [ ] Update the docs and the README program row (link spec/plan/status).
- [ ] Run:
  - `cargo fmt --all -- --check` (expect only pre-existing unrelated newline warnings, if any)
  - `cargo clippy -p forge-jobs --features postgres --all-targets -- -D warnings`
  - `cargo test -p forge-jobs --features postgres --no-fail-fast`
  - `cargo test -p forge-module-task --lib`
  - `cargo test -p forge-admin-server --lib`
  - `powershell -File scripts/check-standards.ps1`
  - `powershell -File scripts/check-dep-edges.ps1`
  - `node scripts/check-docs-links.mjs`
- [ ] Record ignored PG tests as skipped unless `FORGE_DATABASE_URL` was used.
- [ ] Do not commit unless the user asks.

## Checkpoints

| After | Verify |
|---|---|
| Tasks 2–3 | Memory/File/Pg all claim with tokens; stale mutations fail; host migration 25 applies; full `forge-jobs` suite green |
| Task 4 | Poison delivery dead-letters; lease-lost is never success; panic/timeout still isolated |
| Task 6 | Schedule rows store `next_fire_at`; due claim is exclusive; fire ledger is gone |
| Task 7 | Scheduler catch-up, no double fire, enqueue failure preserves next fire |
| Task 9 | Docs/gates green; PG ignored tests reported honestly |

## Plan B/C (separate files, not implemented here)

- **Plan B — Jobs Operability:** `forge_job_runs`, run list/detail, backlog/oldest
  gauges, retention, Admin UI. Depends on Task 3's claim/run identity.
- **Plan C — Transactional Enqueue:** `job.enqueue_requested` outbox event,
  relay idempotency, payment settle migration. Depends on the unique-key
  semantics already fixed and Task 3's delivery identity.
