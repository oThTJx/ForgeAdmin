> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Jobs Operability Implementation Plan

> **Status: Implemented (inline).** Run history, Admin API/UI, metrics, and
> retention landed; Pg integration probes remain opt-in (`#[ignore]`).

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` (recommended) or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give operators durable, queryable job-run history (who ran what, how
long, why it failed), backlog/oldest metrics with bounded labels, and retention
so Plan A’s claim/delivery identity is visible without depending on in-memory
`recent`.

**Architecture:** Each successful claim opens one `forge_job_runs` row keyed by
`{job_id}:{deliveries}`. The worker updates that row to a terminal status when
the delivery ends (`succeeded` / `failed` / `cancelled` / `dead` /
`lease_lost`). Admin lists runs from Postgres (Memory store for tests). Metrics
expose backlog gauges and per-job counters using registered job names only.
Retention follows the existing `task.purge_dead_letters` pattern with a 7-day
default. Payload stays on the queue/dead-letter row only — never copied into
runs.

**Tech Stack:** Rust 1.88, Tokio, SQLx/PostgreSQL, `forge-jobs` +
`forge-module-task`, Axum Admin routes, existing `forge-web-axum` metrics,
React jobs page.

**Spec:** `docs/superpowers/specs/2026-12-10-jobs-reliability-design.md` §5.4,
§9, §11 (run/payload rule), §14 stage B.

**Depends on:** Plan A landed (claim / `deliveries` / `lease_token` /
`JobOutcome::{DeadLettered,LeaseLost}` / durable schedules). Do **not** reopen
Plan A fencing or scheduler work.

## Global Constraints

- At-least-once execution; handlers remain idempotent. Runs record deliveries;
  they do not change queue semantics.
- Postgres is authoritative for runs in production. Memory mirrors for tests.
- `Module / Bundle / Profile / Seam / Contribution` vocabulary stays unchanged.
- Migrations are append-only. Host versions 1–26 are frozen; add **27**
  (`jobs-run-history`) and update the host-ledger assertion to end at 27.
- Do not store job payload (or secrets) on `forge_job_runs`.
- Metric `job` labels: registered names only; anything else → `unknown`.
- `schedule_id` metric labels only when the schedule set is bounded (existing
  schedules); prefer recording schedule lag from schedule rows, not unbounded
  cardinality.
- Every task starts with a failing test, then implementation, then a focused
  test run. Keep the suite green between tasks.
- Do not commit unless the human partner explicitly authorizes commits.
- Do not print database URLs or secrets in test output.
- Do not expand into Plan C (outbox enqueue).

## Review Focus (the whole branch)

1. **Claim → run row:** after `dequeue`, a `running` run exists with matching
   `job_id`, `delivery`, `attempt`, `worker_id`.
2. **Terminal update:** success / fail / dead / cancel / lease-lost each set
   `finished_at`, `duration_ms`, and status; no orphan `running` after complete.
3. **Admin list:** filter by status/name/job_id; returns `total`; does not
   require process-local `recent`.
4. **Metrics cardinality:** unknown job name collapses to `unknown`; no raw
   job ids as labels.
5. **Retention:** runs older than retention window are deleted; active
   `running` rows younger than lease horizon are kept.
6. **Upgrade:** migration 27 is additive; empty table is fine; old binaries
   ignore the table.

## File Map

| File | Responsibility |
|---|---|
| `crates/runtime/forge-jobs/src/run.rs` | `JobRun`, `JobRunStatus`, `JobRunStore`, Memory store |
| `crates/runtime/forge-jobs/src/postgres.rs` | `PgJobRunStore` + schema SQL helper |
| `crates/runtime/forge-jobs/src/worker.rs` | Start/finish run around each delivery |
| `crates/runtime/forge-jobs/src/lib.rs` | Re-exports |
| `crates/runtime/forge-jobs/tests/job_runs.rs` | Memory run lifecycle tests |
| `crates/runtime/forge-jobs/tests/pg_job_runs.rs` | Opt-in Pg probes (`#[ignore]`) |
| `apps/forge-admin/server/src/database/migrations.rs` | Host migration 27 |
| `crates/modules/forge-module-task/src/routes.rs` | `GET /admin/jobs/runs` + detail |
| `crates/modules/forge-module-task/src/lib.rs` | Inject `JobRunStore` into `JobAdminState` |
| `crates/modules/forge-module-task/src/retention.rs` | `task.purge_job_runs` handler |
| `apps/forge-admin/server/src/wiring/jobs.rs` | Wire Pg/Memory run store + retention job |
| `apps/forge-admin/server/src/worker_host.rs` | Pass run store + `worker_id` into `JobWorker` |
| `crates/adapters/forge-web-axum/src/metrics.rs` | Jobs backlog/duration/counters |
| `apps/forge-admin/web/src/core/http/admin-api.ts` | Runs API client |
| `apps/forge-admin/web/src/modules/ops/jobs/page.tsx` | Runs tab |
| `docs/ops/DASHBOARDS.md`, `docs/ops/RUNBOOKS.md`, `CHANGELOG.md` | Operator docs |

---

### Task 1: JobRun Contract + Memory Store

**Files:**
- Create: `crates/runtime/forge-jobs/src/run.rs`
- Modify: `crates/runtime/forge-jobs/src/lib.rs`
- Test: `crates/runtime/forge-jobs/tests/job_runs.rs` (new)

**Interfaces:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobRunStatus {
    Running,
    Succeeded,
    Failed,
    Cancelled,
    Dead,
    LeaseLost,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JobRun {
    pub id: String,                 // "{job_id}:{deliveries}"
    pub job_id: String,
    pub name: String,
    pub attempt: u32,
    pub delivery: u32,
    pub worker_id: String,
    pub status: JobRunStatus,
    pub scheduled_for: Option<u64>, // unix secs; optional
    pub started_at: u64,
    pub finished_at: Option<u64>,
    pub duration_ms: Option<u64>,
    pub error: Option<String>,
    pub trace_id: Option<String>,
    pub schedule_id: Option<String>,
}

pub struct JobRunListQuery {
    pub status: Option<JobRunStatus>,
    pub name: Option<String>,
    pub job_id: Option<String>,
    pub limit: usize,   // default 50, max 200
    pub offset: usize,
}

pub struct JobRunList {
    pub total: u64,
    pub items: Vec<JobRun>,
}

pub trait JobRunStore: Send + Sync {
    fn start(&self, run: JobRun) -> JobRunFuture<'_, ()>;
    fn finish(
        &self,
        id: &str,
        status: JobRunStatus,
        finished_at: u64,
        duration_ms: u64,
        error: Option<String>,
    ) -> JobRunFuture<'_, ()>;
    fn get(&self, id: String) -> JobRunFuture<'_, Option<JobRun>>;
    fn list(&self, query: JobRunListQuery) -> JobRunFuture<'_, JobRunList>;
    fn purge_finished(&self, older_than_unix: u64) -> JobRunFuture<'_, u64>;
}

pub fn run_id(job_id: &str, delivery: u32) -> String {
    format!("{job_id}:{delivery}")
}
```

- [ ] **Step 1: Write the failing test**

```rust
// crates/runtime/forge-jobs/tests/job_runs.rs
use forge_jobs::{
    run_id, JobRun, JobRunListQuery, JobRunStatus, JobRunStore, MemoryJobRunStore,
};

#[tokio::test]
async fn memory_run_start_and_finish_round_trip() {
    let store = MemoryJobRunStore::new();
    let id = run_id("job-1", 2);
    store
        .start(JobRun {
            id: id.clone(),
            job_id: "job-1".into(),
            name: "demo.echo".into(),
            attempt: 1,
            delivery: 2,
            worker_id: "w1".into(),
            status: JobRunStatus::Running,
            scheduled_for: None,
            started_at: 100,
            finished_at: None,
            duration_ms: None,
            error: None,
            trace_id: Some("trace".into()),
            schedule_id: None,
        })
        .await
        .expect("start");

    store
        .finish(&id, JobRunStatus::Succeeded, 150, 50, None)
        .await
        .expect("finish");

    let got = store.get(id.clone()).await.expect("get").expect("present");
    assert_eq!(got.status, JobRunStatus::Succeeded);
    assert_eq!(got.duration_ms, Some(50));
    assert_eq!(got.finished_at, Some(150));

    let list = store
        .list(JobRunListQuery {
            status: Some(JobRunStatus::Succeeded),
            name: Some("demo.echo".into()),
            job_id: None,
            limit: 50,
            offset: 0,
        })
        .await
        .expect("list");
    assert_eq!(list.total, 1);
    assert_eq!(list.items[0].id, id);
}
```

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p forge-jobs --test job_runs -- --nocapture`

Expected: compile failure (`MemoryJobRunStore` / `JobRun` missing).

- [ ] **Step 3: Implement minimal types + Memory store**

Create `run.rs` with the types above. `MemoryJobRunStore` keeps a
`Mutex<Vec<JobRun>>`. `start` upserts by id (idempotent reclaim rewrite).
`finish` no-ops with `Ok(())` if id missing (stale finish after purge).
`list` filters then sorts by `started_at` descending. `purge_finished`
deletes rows where `finished_at < older_than_unix` (never deletes
`status=running`).

Export from `lib.rs`.

- [ ] **Step 4: Run test to verify it passes**

Run: `cargo test -p forge-jobs --test job_runs -- --nocapture`

Expected: PASS.

- [ ] **Step 5: Commit** (only if human authorizes)

```bash
git add crates/runtime/forge-jobs/src/run.rs crates/runtime/forge-jobs/src/lib.rs crates/runtime/forge-jobs/tests/job_runs.rs
git commit -m "$(cat <<'EOF'
feat(jobs): add JobRunStore contract and memory adapter

EOF
)"
```

---

### Task 2: Worker Records Runs Around Each Delivery

**Files:**
- Modify: `crates/runtime/forge-jobs/src/worker.rs`
- Modify: `crates/runtime/forge-jobs/tests/jobs_runtime.rs`
- Modify: `crates/runtime/forge-jobs/tests/job_runs.rs` (add worker integration)
- Modify: `apps/forge-admin/server/src/worker_host.rs` (wire later in Task 5 if needed; skeleton `with_run_store` here)

**Interfaces:**

```rust
impl JobWorker {
    pub fn with_run_store(mut self, store: Arc<dyn JobRunStore>, worker_id: String) -> Self;
}
```

Behavior:

1. Immediately after a successful `dequeue` (and before handler), if a run store
   is configured, `start` a `Running` run with
   `id = run_id(&envelope.id, deliveries)`, `attempt`, `delivery`,
   `schedule_id`, `trace_id` from envelope, `started_at = now`.
2. On every terminal outcome path, `finish` with mapped status:
   - `Succeeded` → `Succeeded`
   - `Failed` → `Failed` (retryable requeue still finishes **this** delivery)
   - `DeadLettered` → `Dead`
   - `Cancelled` → `Cancelled`
   - `LeaseLost` → `LeaseLost`
   - `Denied` → `Failed` with error `denied:{reason}` (design status enum has
     no `denied`)
3. Run-store errors are logged; they must **not** fail the job outcome or
   block queue `complete`/`abandon`.
4. No run store configured → behavior identical to Plan A (tests without store
   stay green).

- [ ] **Step 1: Write the failing test**

```rust
#[tokio::test]
async fn worker_persists_run_for_successful_delivery() {
    let queue = Arc::new(MemoryJobQueue::new());
    let runs = Arc::new(MemoryJobRunStore::new());
    let mut reg = JobRegistry::new();
    reg.register(JobDefinition::new("ok"), Arc::new(OkJob))
        .unwrap();
    let worker = JobWorker::new(reg, queue.clone())
        .with_run_store(runs.clone(), "worker-a".into());
    let principal = JobPrincipal::anonymous();
    let env = worker
        .enqueue(&principal, "ok", json!({}))
        .await
        .unwrap();
    let outcome = worker.run_once(&principal).await.unwrap();
    assert_eq!(outcome, JobOutcome::Succeeded);
    let run = runs
        .get(run_id(&env.id, 1))
        .await
        .unwrap()
        .expect("run row");
    assert_eq!(run.status, JobRunStatus::Succeeded);
    assert_eq!(run.worker_id, "worker-a");
    assert_eq!(run.delivery, 1);
}
```

Also add `worker_persists_dead_run_on_terminal_failure` expecting
`JobRunStatus::Dead` when non-retryable fails.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p forge-jobs --test job_runs worker_persists -- --nocapture`

Expected: FAIL (`with_run_store` missing or no run written).

- [ ] **Step 3: Implement worker hooks**

Add optional `run_store: Option<Arc<dyn JobRunStore>>` and `worker_id: String`
(default `"unknown"`). Helper:

```rust
async fn record_start(&self, envelope: &JobEnvelope, deliveries: u32) { ... }
async fn record_finish(&self, envelope: &JobEnvelope, deliveries: u32, outcome: &JobOutcome, started: Instant) { ... }
```

Call `record_start` right after claim acceptance; call `record_finish` on every
return path that concludes the delivery (including delivery-cap and unknown-job
dead-letter paths). Map outcomes as specified.

- [ ] **Step 4: Run focused tests**

Run:

```bash
cargo test -p forge-jobs --test job_runs -- --nocapture
cargo test -p forge-jobs --test jobs_runtime -- --nocapture
cargo test -p forge-jobs --test dead_letter --test delivery_cap --test panic_isolation --test job_timeout -- --nocapture
```

Expected: all PASS.

- [ ] **Step 5: Commit** (only if human authorizes)

```bash
git add crates/runtime/forge-jobs/src/worker.rs crates/runtime/forge-jobs/tests/job_runs.rs
git commit -m "$(cat <<'EOF'
feat(jobs): record durable runs around each worker delivery

EOF
)"
```

---

### Task 3: Host Migration 27 + PgJobRunStore

**Files:**
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Modify: `crates/runtime/forge-jobs/src/postgres.rs` (or new `pg_runs` section)
- Test: `crates/runtime/forge-jobs/tests/pg_job_runs.rs` (new, `#[ignore]`)
- Test: host ledger assertion update in `migrations.rs`

**SQL (migration 27 `jobs-run-history`):**

```sql
CREATE TABLE IF NOT EXISTS forge_job_runs (
    id TEXT PRIMARY KEY,
    job_id TEXT NOT NULL,
    name TEXT NOT NULL,
    attempt INT NOT NULL DEFAULT 0,
    delivery INT NOT NULL DEFAULT 1,
    worker_id TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    scheduled_for TIMESTAMPTZ,
    started_at TIMESTAMPTZ NOT NULL,
    finished_at TIMESTAMPTZ,
    duration_ms BIGINT,
    error TEXT,
    trace_id TEXT,
    schedule_id TEXT
);
CREATE INDEX IF NOT EXISTS forge_job_runs_job_id_idx ON forge_job_runs (job_id);
CREATE INDEX IF NOT EXISTS forge_job_runs_status_started_idx
  ON forge_job_runs (status, started_at DESC);
CREATE INDEX IF NOT EXISTS forge_job_runs_finished_idx
  ON forge_job_runs (finished_at)
  WHERE finished_at IS NOT NULL;
```

- [ ] **Step 1: Write failing ledger + Pg tests**

Host ledger test: last version is 27 / `jobs-run-history`; versions 25/26
assertions remain.

Pg probe (`#[ignore = "requires FORGE_DATABASE_URL"]`):

```rust
#[tokio::test]
#[ignore = "requires FORGE_DATABASE_URL"]
async fn pg_run_store_start_finish_list() {
    // connect, ensure_schema including runs, start+finish, list by name
    // assert deliveries read back; purge_finished removes old finished rows only
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-admin-server host_ledger -- --nocapture`

Expected: FAIL (last version still 26).

- [ ] **Step 3: Implement migration + PgJobRunStore**

Append migration 27. Implement `PgJobRunStore::new(db)` with the trait methods.
`start` uses `INSERT ... ON CONFLICT (id) DO UPDATE` for reclaim rewrites of the
same delivery id. `finish` updates only if row exists. `list` uses
`COUNT(*) OVER()` or separate count query; order `started_at DESC`.
`purge_finished` deletes `WHERE finished_at < $1`.

Keep `SCHEMA_SQL` / `ensure_schema` in forge-jobs aligned for disposable Pg
tests (same columns/indexes).

- [ ] **Step 4: Run tests**

```bash
cargo test -p forge-admin-server host_ledger -- --nocapture
cargo test -p forge-jobs --features postgres --test pg_job_runs -- --nocapture
# optional live:
# cargo test -p forge-jobs --features postgres --test pg_job_runs -- --ignored --nocapture
```

Expected: ledger PASS; ignored probe compiles; live probe PASS when URL set.

- [ ] **Step 5: Commit** (only if human authorizes)

```bash
git add apps/forge-admin/server/src/database/migrations.rs crates/runtime/forge-jobs/src/postgres.rs crates/runtime/forge-jobs/tests/pg_job_runs.rs
git commit -m "$(cat <<'EOF'
feat(jobs): add forge_job_runs table and PgJobRunStore

EOF
)"
```

---

### Task 4: Admin Runs List + Detail APIs

**Files:**
- Modify: `crates/modules/forge-module-task/src/lib.rs` (`JobAdminState` gains `runs`)
- Modify: `crates/modules/forge-module-task/src/routes.rs`
- Modify: `apps/forge-admin/server/src/wiring/jobs.rs`
- Test: unit tests in `routes.rs` modules + any existing route suite

**HTTP:**

- `GET /admin/jobs/runs?status=&name=&job_id=&limit=&offset=`
  - perm: `task.access`
  - response: `{ "data": { "total": N, "items": [JobRun...] } }`
  - default `limit=50`, clamp `1..=200`
- `GET /admin/jobs/runs/{id}`
  - perm: `task.access`
  - 404 when missing
  - response: `{ "data": JobRun }`

Do **not** remove `/admin/jobs` snapshot yet; keep `recent` as a best-effort
enqueue ring for this plan. Runs are the durable history source. Optionally
add `"runs_preview": items` (limit 20) to the snapshot for the UI — only if it
avoids a second round-trip; otherwise the Runs tab calls the new endpoint.

- [ ] **Step 1: Write failing route tests**

```rust
#[tokio::test]
async fn list_runs_returns_total_and_filters_by_name() {
    let admin = admin_with_runs(); // helper that seeds MemoryJobRunStore
    // insert two runs with different names via store.start
    // call list handler / internal helper list_runs_query
    // assert total + filtered items
}

#[tokio::test]
async fn get_run_missing_is_not_found() {
    let admin = admin_with_runs();
    assert!(matches!(
        get_run_by_id(&admin, "missing").await,
        Err(WebError::NotFound)
    ));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-task list_runs_returns -- --nocapture`

Expected: FAIL (no helper / no runs field).

- [ ] **Step 3: Implement**

Extend `JobAdminState::new(..., runs: Arc<dyn JobRunStore>)`. Update all test
constructors. Register routes next to existing job routes. Wire Pg run store in
`wiring/jobs.rs` (same DB as `PgJobQueue`). Memory profile uses
`MemoryJobRunStore`.

- [ ] **Step 4: Run tests**

```bash
cargo test -p forge-module-task -- --nocapture
```

Expected: PASS.

- [ ] **Step 5: Commit** (only if human authorizes)

```bash
git add crates/modules/forge-module-task apps/forge-admin/server/src/wiring/jobs.rs
git commit -m "$(cat <<'EOF'
feat(task): expose Admin job run list and detail APIs

EOF
)"
```

---

### Task 5: Wire Worker Host + Metrics

**Files:**
- Modify: `apps/forge-admin/server/src/worker_host.rs`
- Modify: `apps/forge-admin/server/src/wiring/jobs.rs`
- Modify: `crates/adapters/forge-web-axum/src/metrics.rs`
- Modify: `docs/ops/DASHBOARDS.md`

**Metrics (bounded labels):**

| Metric | Type | Labels |
|---|---|---|
| `forge_jobs_enqueued_total` | counter | `job` |
| `forge_jobs_started_total` | counter | `job` |
| `forge_jobs_finished_total` | counter | `job`, `outcome` |
| `forge_jobs_duration_seconds` | histogram | `job` |
| `forge_jobs_backlog` | gauge | `state` ∈ `pending\|running\|delayed\|dead` |
| `forge_jobs_oldest_pending_seconds` | gauge | (none) |
| `forge_jobs_schedule_lag_seconds` | gauge | `schedule_id` (only known schedule ids) |

Helpers on `Metrics` (or a small `JobsMetrics` facade used by worker/scheduler):

```rust
pub fn job_label(registered: &JobRegistry, name: &str) -> &'static str; // not static — return Cow/String "unknown"
pub fn record_job_enqueued(&self, job: &str);
pub fn record_job_started(&self, job: &str);
pub fn record_job_finished(&self, job: &str, outcome: &str, duration: Duration);
pub fn set_jobs_backlog(&self, pending: u64, running: u64, delayed: u64, dead: u64);
pub fn set_oldest_pending_seconds(&self, secs: f64);
pub fn set_schedule_lag_seconds(&self, schedule_id: &str, lag: f64);
```

`outcome` label values: `succeeded|failed|dead_lettered|cancelled|lease_lost|denied`
(align with existing `DOMAIN_JOB` event names where possible).

Backlog scrape: scheduler tick or a 15s admin/worker refresh calls
`queue.stats()` plus `oldest pending` SQL:

```sql
SELECT EXTRACT(EPOCH FROM (NOW() - MIN(available_at)))
FROM forge_jobs
WHERE status = 'pending' AND available_at <= NOW();
```

Schedule lag: for each enabled schedule,
`max(0, now - next_fire_at)` when overdue; else 0. Cap the number of labeled
series to listed schedules (already bounded by DB rows).

- [ ] **Step 1: Write failing metrics unit test**

```rust
#[test]
fn jobs_metrics_collapse_unknown_job_label() {
    let metrics = Metrics::new();
    metrics.record_job_finished("not-registered-xyz", "succeeded", Duration::from_millis(3));
    let text = metrics.render();
    assert!(text.contains("job=\"unknown\""));
    assert!(!text.contains("not-registered-xyz"));
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-web-axum jobs_metrics_collapse -- --nocapture`

Expected: FAIL (method missing).

- [ ] **Step 3: Implement metrics + host wiring**

Add series maps; render Prometheus text. `WorkerHost` accepts
`Arc<dyn JobRunStore>` and a stable `worker_id` (`hostname` or uuid from boot).
`JobWorker::new(...).with_run_store(runs, worker_id)`. Record started/finished
around `run_once` in the host loop (or inside worker when metrics handle is
injected — prefer host loop to avoid coupling forge-jobs to Prometheus).

If recording inside host loop: host already matches on `JobOutcome`; add
duration tracking there. Run-store recording stays inside worker (Task 2).

- [ ] **Step 4: Run tests**

```bash
cargo test -p forge-web-axum -- --nocapture
cargo test -p forge-admin-server --lib -- --nocapture
```

Expected: PASS.

- [ ] **Step 5: Update DASHBOARDS.md Jobs panel** with the new series and an
  alert on `forge_jobs_oldest_pending_seconds > 300` for 10m.

- [ ] **Step 6: Commit** (only if human authorizes)

```bash
git add crates/adapters/forge-web-axum apps/forge-admin/server/src/worker_host.rs apps/forge-admin/server/src/wiring/jobs.rs docs/ops/DASHBOARDS.md
git commit -m "$(cat <<'EOF'
feat(jobs): wire run store into workers and expose backlog metrics

EOF
)"
```

---

### Task 6: Run Retention Job

**Files:**
- Modify: `crates/modules/forge-module-task/src/retention.rs`
- Modify: `crates/modules/forge-module-task/src/lib.rs` (register job)
- Modify: `apps/forge-admin/server/src/wiring/jobs.rs` (seed schedule optional)
- Test: retention unit test with MemoryJobRunStore

**Behavior:**

- Job name: `task.purge_job_runs`
- Permission: `task.run` (same family as dead-letter purge)
- Payload: `{ "older_than_secs": u64 }` default **7 days**
  (`7 * 24 * 3600`)
- Calls `runs.purge_finished(now - older_than_secs)`
- Does not delete `running` rows

Optional: HTTP `POST /admin/jobs/runs/purge` mirroring dead-letter purge for
operators (perm `task.schedule` or `task.access` — use `task.schedule` to match
dead purge sensitivity). If added, include audit event `purge_runs`.

- [ ] **Step 1: Write failing test**

```rust
#[tokio::test]
async fn purge_job_runs_deletes_only_old_finished() {
    let runs = Arc::new(MemoryJobRunStore::new());
    // start+finish old succeeded (started_at/finished_at = 1)
    // start running (no finish)
    // start+finish recent
    let job = PurgeJobRunsJob::new(runs.clone());
    let out = job.invoke(/* payload older_than_secs large */).await.unwrap();
    assert_eq!(out["purged"], 1);
    assert!(runs.get(run_id("old", 1)).await.unwrap().is_none());
    assert!(runs.get(run_id("running", 1)).await.unwrap().is_some());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-task purge_job_runs -- --nocapture`

Expected: FAIL.

- [ ] **Step 3: Implement handler + contribution registration**

Mirror `PurgeDeadLettersJob`. Register via `JobHandlerContribution` merge in
`TaskModule::contribute` (or host wiring if dead-letter purge is host-wired —
follow the existing dead-letter registration path exactly).

- [ ] **Step 4: Run tests**

```bash
cargo test -p forge-module-task -- --nocapture
```

Expected: PASS.

- [ ] **Step 5: Commit** (only if human authorizes)

```bash
git add crates/modules/forge-module-task
git commit -m "$(cat <<'EOF'
feat(task): add task.purge_job_runs retention handler

EOF
)"
```

---

### Task 7: Admin UI Runs Tab

**Files:**
- Modify: `apps/forge-admin/web/src/core/http/admin-api.ts`
- Modify: `apps/forge-admin/web/src/core/platform/types.ts` (add `JobRun` type)
- Modify: `apps/forge-admin/web/src/modules/ops/jobs/page.tsx`
- Modify: `apps/forge-admin/web/src/core/i18n/locales/en/ops.ts`
- Modify: `apps/forge-admin/web/src/core/i18n/locales/zh/ops.ts`
- Test: existing jobs page test if present; otherwise a focused vitest for API
  typing / query key

**UI:**

- New tab `runs` on the jobs page.
- Table columns: `name`, `status`, `delivery`, `attempt`, `worker_id`,
  `started_at`, `duration_ms`, `error` (truncated), `schedule_id`.
- Filters: status select + name input.
- Pagination via `limit`/`offset` using `total`.
- Detail drawer/modal on row click → `GET /admin/jobs/runs/{id}`.
- Keep existing Recent / Dead / Schedules tabs.

Query key: `["jobs", "runs", { status, name, offset }]`.

- [ ] **Step 1: Write failing frontend test** (if the package has page tests;
  otherwise skip to implementation and rely on `pnpm --filter forge-admin-web
  run check:layers` + typecheck)

- [ ] **Step 2: Implement client + tab**

- [ ] **Step 3: Verify**

```bash
pnpm --filter forge-admin-web run check:layers
pnpm --filter forge-admin-web exec tsc --noEmit
```

Expected: PASS.

- [ ] **Step 4: Commit** (only if human authorizes)

```bash
git add apps/forge-admin/web
git commit -m "$(cat <<'EOF'
feat(admin-web): add job runs tab backed by durable history API

EOF
)"
```

---

### Task 8: Docs + README Status

**Files:**
- Modify: `docs/superpowers/README.md` (Plan B → plan path; status Planned →
  leave Planned until implementation lands; once this plan file exists, set
  Plan column to the file and keep Status **Planned**)
- Modify: `docs/superpowers/specs/2026-12-10-jobs-reliability-design.md` §14
  (already points at `jobs-operability.md`)
- Modify: `CHANGELOG.md` (Unreleased note for upcoming operability — only when
  implementation merges; for plan-only landing, skip CHANGELOG)
- Modify: `docs/ops/RUNBOOKS.md` — “investigate failed job” steps using runs API
- Modify: `docs/UPGRADING.md` — migration 27 additive, no downtime beyond brief
  lock on CREATE INDEX

- [ ] **Step 1: Update README Plan B cell** to
  `[plan](plans/2026-12-10-jobs-operability.md)` / Status **Planned**.

- [ ] **Step 2: Add RUNBOOK entry**

Symptom: “job failed / stuck / dead-lettered” → list runs by `job_id` or name →
inspect `error` / `delivery` / `lease_lost` → requeue dead letter if needed →
check `forge_jobs_oldest_pending_seconds`.

- [ ] **Step 3: Commit** (only if human authorizes)

```bash
git add docs/superpowers/README.md docs/ops/RUNBOOKS.md docs/UPGRADING.md
git commit -m "$(cat <<'EOF'
docs(jobs): publish Plan B operability plan and operator runbook hooks

EOF
)"
```

---

## Acceptance Matrix (Plan B)

| # | Scenario | Expectation |
|---|---|---|
| B1 | Successful delivery | One run row `succeeded` with duration |
| B2 | Retryable failure then success | Two runs: delivery1 `failed`, delivery2 `succeeded` |
| B3 | Max attempts / non-retryable | Terminal run status `dead` |
| B4 | Lease lost after reclaim | First delivery run `lease_lost`; new delivery new run |
| B5 | Admin list filter | `total` correct; pagination stable |
| B6 | Metrics unknown job | Label `unknown` only |
| B7 | Retention | Finished older than window gone; `running` kept |
| B8 | Migration 27 on empty DB | Table+indexes exist; host ledger ends at 27 |

## Risks

| Risk | Likelihood | Mitigation |
|---|---|---|
| Run write fails mid-flight | Medium | Log + continue; queue remains authoritative |
| Orphan `running` after crash | Medium | Reclaim creates a **new** delivery/run; old `running` ages out via retention only after manual finish **or** add a follow-up sweeper that marks `running` older than `2*lease` as `lease_lost` — include a small sweeper in Task 6 if tests show orphans accumulate |
| High cardinality schedule lag | Low | Only label known schedule ids from DB list |
| Host vs module migration ownership | Low | Keep jobs tables on host ledger (25–27) for consistency with Plan A |
| UI scope creep | Medium | One Runs tab only; no new shell |

## Open Questions

None for Plan B scope. Orphan-running sweeper is an in-plan mitigation (Task 6)
if crash tests leave permanent `running` rows; default retention alone is not
enough for never-finished rows.

## Self-Review

1. **Spec coverage:** §5.4 table → Task 3; §9 APIs → Task 4; §9 metrics →
   Task 5; §9 retention → Task 6; payload ban → Global Constraints + Task 1/3;
   stage B filename → this plan.
2. **Placeholders:** none intentionally left; UI test softens only when no
   existing page harness exists.
3. **Type consistency:** `JobRunStatus`, `run_id`, `JobRunStore` names are
   stable across Tasks 1–7.
