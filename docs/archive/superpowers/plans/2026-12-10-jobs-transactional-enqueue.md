> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Jobs Transactional Enqueue Implementation Plan

> **Status: Implemented (inline).** `job.enqueue_requested` contract + host
> listener; payment settle dual outbox; reconcile/refund via store outbox.
> Do not reopen Plan A fencing or Plan B run history.

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` (recommended) or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make critical job enqueue at-least-once and crash-safe by appending a
`job.enqueue_requested` outbox event in the same Postgres transaction as the
business write, then letting the existing outbox relay call `JobQueue::enqueue_with`.

**Architecture:** Reuse `forge_events` outbox + `OutboxRelay` + `EventDispatcher`.
Producers build a typed `JobEnqueueRequest` (required `unique_key`) and append
`EventEnvelope { name: "job.enqueue_requested", ... }`. A host listener turns
that event into `enqueue_with`. First producers: payment settle, reconcile, and
refund. Direct `JobQueue` enqueue remains for Admin redrive / recovery and for
modules not yet migrated; those paths must still log enqueue failures.

**Tech Stack:** Rust 1.88, Tokio, SQLx/PostgreSQL, `forge-jobs`, `forge-events`,
`forge-module-payment`, host listeners under `apps/forge-admin/server`.

**Spec:** `docs/superpowers/specs/2026-12-10-jobs-reliability-design.md` §10,
§11 (no secrets on runs — payload stays on queue), §14 stage C.

**Depends on:** Plan A (active `unique_key`) and Plan B (optional; no hard
coupling). Outbox schema already exists (host migration `12-transactional-outbox`).
**No new host migration** unless a gap is discovered.

## Global Constraints

- At-least-once: relay may deliver `job.enqueue_requested` more than once;
  `unique_key` is mandatory so `enqueue_with` is idempotent.
- Payload may contain business fields needed by the job handler; do not copy
  secrets into run history (Plan B already forbids that).
- Vocabulary: Module / Bundle / Profile / Seam / Contribution only.
- Do not invent a second outbox or a second relay loop.
- Do not change claim/lease fencing or `forge_job_runs`.
- Every task starts with a failing test, then implementation, then a focused
  test run. Keep the suite green between tasks.
- Do not commit unless the human partner explicitly authorizes commits.
- Do not print database URLs or secrets in test output.
- Do not expand into AI assistant / Temporal / new HTTP frameworks.

## Review Focus (the whole branch)

1. **Missing unique_key fails closed** at encode time and at the listener.
2. **Duplicate outbox delivery** does not create a second active job.
3. **Payment settle** appends `job.enqueue_requested` in the same tx as the
   attempt update (and may keep `payment.settled` for domain observers).
4. **Reconcile / refund** no longer rely solely on post-commit best-effort
   enqueue for the happy path.
5. **Admin redrive / recovery** may still call `JobQueue` directly but must
   surface errors (already true for recovery).

## File Map

| File | Responsibility |
|---|---|
| `crates/runtime/forge-jobs/src/enqueue_request.rs` | `JobEnqueueRequest`, topic const, encode/decode |
| `crates/runtime/forge-jobs/src/lib.rs` | Re-exports |
| `crates/runtime/forge-jobs/tests/enqueue_request.rs` | Codec + unique_key fail-closed |
| `apps/forge-admin/server/src/events/mod.rs` | `JOB_ENQUEUE_REQUESTED` topic const |
| `apps/forge-admin/server/src/listeners/mod.rs` | `JobEnqueueRequestedHandler`; retire payment-settled→enqueue |
| `crates/modules/forge-module-payment/src/reconcile.rs` | Build settle enqueue request alongside settlement event |
| `crates/modules/forge-module-payment/src/store/{mod,memory,postgres}.rs` | Insert both outbox rows in one tx |
| `crates/modules/forge-module-payment/src/service.rs` | Reconcile/refund via outbox when appender/store supports it |
| `docs/ops/RUNBOOKS.md`, `docs/UPGRADING.md`, `docs/superpowers/README.md` | Operator + status |

## Current Seams (do not rediscover)

- Outbox relay already starts in `apps/forge-admin/server/src/wiring/outbox.rs`.
- `PaymentSettledHandler` today listens to `payment.settled` and calls
  `enqueue_with(..., unique_key = "payment.settled:{event.id}")` in
  `apps/forge-admin/server/src/listeners/mod.rs`.
- Postgres settlement already inserts `payment.settled` into `forge_outbox`
  inside `settle_attempt_from_query` (`forge-module-payment` store).
- Reconcile/refund helpers in `service.rs` call `jobs.enqueue_with` after the
  business write and only `tracing::error!` on failure — that is the window
  Plan C closes for the first batch.

---

### Task 1: JobEnqueueRequest Contract

**Files:**
- Create: `crates/runtime/forge-jobs/src/enqueue_request.rs`
- Modify: `crates/runtime/forge-jobs/src/lib.rs`
- Test: `crates/runtime/forge-jobs/tests/enqueue_request.rs`

**Interfaces:**

```rust
pub const TOPIC_JOB_ENQUEUE_REQUESTED: &str = "job.enqueue_requested";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct JobEnqueueRequest {
    pub name: String,
    pub payload: serde_json::Value,
    /// Required. Active-key uniqueness (pending|running) makes relay retries safe.
    pub unique_key: String,
    #[serde(default)]
    pub priority: i32,
    #[serde(default)]
    pub available_at_ms: Option<u64>,
    #[serde(default)]
    pub actor: Option<crate::JobActor>,
    #[serde(default)]
    pub trace_context: Option<forge_contracts::obs::TraceContext>,
    #[serde(default)]
    pub schedule_id: Option<String>,
    #[serde(default)]
    pub enqueue_id: Option<String>,
}

pub fn enqueue_requested_event(
    request: JobEnqueueRequest,
) -> Result<forge_contracts::events::EventEnvelope, crate::JobError>;

pub fn parse_enqueue_request(
    event: &forge_contracts::events::EventEnvelope,
) -> Result<JobEnqueueRequest, crate::JobError>;

impl JobEnqueueRequest {
    pub fn into_enqueue(self) -> (crate::JobEnvelope, forge_contracts::jobs::EnqueueOptions);
}
```

Encode rules:
- `unique_key` trimmed empty → `JobError::Message("job.enqueue_requested requires unique_key")`.
- `name` trimmed empty → same style error.
- Event `name` must be `TOPIC_JOB_ENQUEUE_REQUESTED`; `version` = 1.
- `into_enqueue` copies fields onto `JobEnvelope` and sets
  `EnqueueOptions { unique_key, priority, available_at_ms, enqueue_id, ..Default::default() }`.

- [ ] **Step 1: Write the failing test**

```rust
// crates/runtime/forge-jobs/tests/enqueue_request.rs
use forge_jobs::{
    enqueue_requested_event, parse_enqueue_request, JobEnqueueRequest,
    TOPIC_JOB_ENQUEUE_REQUESTED,
};
use serde_json::json;

#[test]
fn encode_requires_unique_key() {
    let err = enqueue_requested_event(JobEnqueueRequest {
        name: "payment.reconcile".into(),
        payload: json!({}),
        unique_key: "  ".into(),
        priority: 0,
        available_at_ms: None,
        actor: None,
        trace_context: None,
        schedule_id: None,
        enqueue_id: None,
    })
    .expect_err("blank unique_key");
    assert!(err.to_string().contains("unique_key"));
}

#[test]
fn round_trip_preserves_fields() {
    let event = enqueue_requested_event(JobEnqueueRequest {
        name: "payment.settled".into(),
        payload: json!({"attempt_id": "a1"}),
        unique_key: "payment.settled:e1".into(),
        priority: 5,
        available_at_ms: Some(1_700_000_000_000),
        actor: None,
        trace_context: None,
        schedule_id: Some("sched-1".into()),
        enqueue_id: Some("enq-1".into()),
    })
    .unwrap();
    assert_eq!(event.name, TOPIC_JOB_ENQUEUE_REQUESTED);
    let req = parse_enqueue_request(&event).unwrap();
    let (envelope, options) = req.into_enqueue();
    assert_eq!(envelope.name, "payment.settled");
    assert_eq!(options.unique_key.as_deref(), Some("payment.settled:e1"));
    assert_eq!(options.priority.0, 5);
    assert_eq!(options.available_at_ms, Some(1_700_000_000_000));
    assert_eq!(envelope.schedule_id.as_deref(), Some("sched-1"));
}
```

- [ ] **Step 2: Run to verify failure**

```bash
cargo test -p forge-jobs --test enqueue_request -- --nocapture
```

Expected: FAIL (module / types missing).

- [ ] **Step 3: Implement**

Add `mod enqueue_request;` and re-export
`JobEnqueueRequest`, `TOPIC_JOB_ENQUEUE_REQUESTED`, `enqueue_requested_event`,
`parse_enqueue_request`.

- [ ] **Step 4: Run tests**

```bash
cargo test -p forge-jobs --test enqueue_request -- --nocapture
```

Expected: PASS.

- [ ] **Step 5: Commit** (only if human authorizes)

```bash
git add crates/runtime/forge-jobs
git commit -m "$(cat <<'EOF'
feat(jobs): add job.enqueue_requested outbox payload contract

EOF
)"
```

---

### Task 2: Host Listener Enqueues From Outbox

**Files:**
- Modify: `apps/forge-admin/server/src/events/mod.rs`
- Modify: `apps/forge-admin/server/src/listeners/mod.rs`
- Test: existing `listeners::tests::payment_settled_event_enqueues_settlement_job`
  (replace / extend) + new `job_enqueue_requested_enqueues_idempotently`

**Behavior:**

```rust
pub const JOB_ENQUEUE_REQUESTED: &str = forge_jobs::TOPIC_JOB_ENQUEUE_REQUESTED;

struct JobEnqueueRequestedHandler {
    jobs: Arc<dyn JobQueue>,
}

impl EventHandler for JobEnqueueRequestedHandler {
    fn handle<'a>(&'a self, event: &'a EventEnvelope) -> EventFuture<'a, ()> {
        Box::pin(async move {
            let request = forge_jobs::parse_enqueue_request(event)
                .map_err(|e| EventError::Message(e.to_string()))?;
            let (envelope, options) = request.into_enqueue();
            self.jobs
                .enqueue_with(envelope, options)
                .await
                .map(|_| ())
                .map_err(|e| EventError::Message(e.to_string()))
        })
    }
}
```

`register_default`:
- Always `dispatcher.subscribe(JOB_ENQUEUE_REQUESTED, JobEnqueueRequestedHandler { jobs })`.
- Under `module-payment`, **remove** `PaymentSettledHandler` (domain
  `payment.settled` stays subscribed only to `TracingEventHandler`). Settlement
  job enqueue moves to Task 3 via `job.enqueue_requested`.

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test]
async fn job_enqueue_requested_enqueues_once_per_unique_key() {
    let queue = Arc::new(MemoryJobQueue::new());
    let mut dispatcher = EventDispatcher::new();
    register_default(&mut dispatcher, queue.clone());

    let event = forge_jobs::enqueue_requested_event(forge_jobs::JobEnqueueRequest {
        name: "demo.echo".into(),
        payload: json!({"n": 1}),
        unique_key: "demo:1".into(),
        priority: 0,
        available_at_ms: None,
        actor: None,
        trace_context: None,
        schedule_id: None,
        enqueue_id: None,
    })
    .unwrap();

    dispatcher.publish(&event).await.unwrap();
    dispatcher.publish(&event).await.unwrap(); // duplicate relay delivery

    let first = queue.dequeue().await.unwrap().expect("job");
    assert_eq!(first.envelope.name, "demo.echo");
    assert!(queue.dequeue().await.unwrap().is_none());
}

#[cfg(feature = "module-payment")]
#[tokio::test]
async fn payment_settled_domain_event_no_longer_enqueues_job() {
    let queue = Arc::new(MemoryJobQueue::new());
    let mut dispatcher = EventDispatcher::new();
    register_default(&mut dispatcher, queue.clone());
    let event = EventEnvelope::new(
        "payment.settled",
        json!({"attempt_id": "pay_1", "tenant_id": "acme", "source": "orders", "payable_id": "o1"}),
    );
    dispatcher.publish(&event).await.unwrap();
    assert!(queue.dequeue().await.unwrap().is_none());
}
```

- [ ] **Step 2: Run to verify failure**

```bash
cargo test -p forge-admin-server job_enqueue_requested -- --nocapture
```

Expected: FAIL (handler missing / old payment handler still enqueues).

- [ ] **Step 3: Implement listener + topic const**

- [ ] **Step 4: Run tests**

```bash
cargo test -p forge-admin-server listeners -- --nocapture
cargo test -p forge-admin-server --lib -- --nocapture
```

Expected: PASS (ignored DB tests remain ignored).

- [ ] **Step 5: Commit** (only if human authorizes)

```bash
git add apps/forge-admin/server/src/events apps/forge-admin/server/src/listeners
git commit -m "$(cat <<'EOF'
feat(host): enqueue jobs from job.enqueue_requested outbox events

EOF
)"
```

---

### Task 3: Payment Settle Writes job.enqueue_requested In-Tx

**Files:**
- Modify: `crates/modules/forge-module-payment/src/reconcile.rs`
  (`settlement_event` callers / new helper)
- Modify: `crates/modules/forge-module-payment/src/store/mod.rs`
- Modify: `crates/modules/forge-module-payment/src/store/postgres.rs`
- Modify: `crates/modules/forge-module-payment/src/store/memory.rs`
- Test: `crates/modules/forge-module-payment/tests/reconcile.rs` (extend)

**Behavior:**

When an attempt settles from query / notification path that already appends
`payment.settled`, also append a second outbox row:

```rust
forge_jobs::enqueue_requested_event(JobEnqueueRequest {
    name: JOB_PAYMENT_SETTLED.into(),
    payload: settlement_event.payload.clone(), // same business payload the job expects
    unique_key: format!("payment.settled:{}", settlement_event.id),
    ..Default::default() // or explicit None fields
})?
```

Store API change (prefer additive):

```rust
async fn settle_attempt_from_query(
    &self,
    tenant_id: &str,
    transition: AttemptTransition,
    provider_trade_no: &str,
    settlement_event: EventEnvelope,
    enqueue_event: EventEnvelope, // job.enqueue_requested
) -> Result<PaymentAttemptRecord, String>;
```

Postgres: same transaction, two `INSERT INTO forge_outbox ... ON CONFLICT DO NOTHING`.
Memory: push both events.

Keep emitting `payment.settled` for tracing / domain observers.

- [ ] **Step 1: Write failing test**

Assert after a successful reconcile-to-Paid:
- outbox contains `payment.settled`
- outbox contains `job.enqueue_requested` whose payload.name/`unique_key` match
- simulating relay via `JobEnqueueRequestedHandler` (or calling
  `parse_enqueue_request` + `enqueue_with`) yields one `payment.settled` job

Use the existing memory fixture in `tests/reconcile.rs`.

- [ ] **Step 2: Run to verify failure**

```bash
cargo test -p forge-module-payment --test reconcile -- --nocapture
```

Expected: FAIL (no enqueue event).

- [ ] **Step 3: Implement dual outbox insert**

Update all call sites of `settle_attempt_from_query` / mirror paths that today
only insert `payment.settled`.

- [ ] **Step 4: Run tests**

```bash
cargo test -p forge-module-payment -- --nocapture
cargo test -p forge-admin-server listeners -- --nocapture
```

Expected: PASS.

- [ ] **Step 5: Commit** (only if human authorizes)

```bash
git add crates/modules/forge-module-payment apps/forge-admin/server/src/listeners
git commit -m "$(cat <<'EOF'
feat(payment): append job.enqueue_requested with settlement outbox row

EOF
)"
```

---

### Task 4: Payment Reconcile + Refund Prefer Outbox

**Files:**
- Modify: `crates/modules/forge-module-payment/src/service.rs`
- Modify: `crates/modules/forge-module-payment/src/store/{mod,memory,postgres}.rs`
  (only if a store method already has an open transaction for the write that
  should enqueue; otherwise append via injected `OutboxStore` / SQL helper on
  the same pool in a short follow-up transaction **only when** the business row
  update is already committed — prefer true same-tx)
- Test: focused unit/integration in `forge-module-payment`

**Target helpers:**

```rust
async fn enqueue_reconcile(...)
async fn enqueue_refund_reconcile(...)
```

Replace direct `jobs.enqueue_with` on the happy path with:

1. Build `JobEnqueueRequest` using the same unique keys already used:
   - reconcile: `payment:reconcile:{attempt_id}`
   - refund: `payment:refund:{refund_id}`
2. Append `job.enqueue_requested` through the payment store’s outbox insert
   helper (new `append_outbox_event(event)` or fold into the transition that
   just committed).

If the surrounding code has **no** transaction today, introduce a small store
method:

```rust
async fn append_outbox(&self, event: EventEnvelope) -> Result<(), String>;
```

and document that reconcile enqueue is “after successful transition, durable
outbox append before returning to caller”. That still closes the “enqueue
error dropped after commit” window relative to process crash mid-`enqueue_with`,
because the outbox row survives and the relay retries.

Keep `jobs: Option<Arc<dyn JobQueue>>` for recovery/redrive. Happy-path
reconcile/refund must not require the in-process queue to be up — only the
outbox table.

- [ ] **Step 1: Write failing tests**

```rust
#[tokio::test]
async fn reconcile_enqueue_writes_outbox_not_queue() {
    // After a path that previously called enqueue_reconcile:
    // - forge_outbox / memory outbox has job.enqueue_requested
    // - JobQueue remains empty until a relay/handler runs
}
```

- [ ] **Step 2: Run to verify failure**

```bash
cargo test -p forge-module-payment reconcile_enqueue -- --nocapture
```

- [ ] **Step 3: Implement**

- [ ] **Step 4: Run tests**

```bash
cargo test -p forge-module-payment -- --nocapture
```

- [ ] **Step 5: Commit** (only if human authorizes)

```bash
git add crates/modules/forge-module-payment
git commit -m "$(cat <<'EOF'
feat(payment): route reconcile and refund enqueue through outbox

EOF
)"
```

---

### Task 5: Recovery / Redrive Stay Direct (Documented)

**Files:**
- Modify: `docs/ops/RUNBOOKS.md`
- Modify: `docs/UPGRADING.md` (short “no schema change” note)
- Optionally leave `recovery.rs` and admin redrive on direct `JobQueue`
  (already fail closed with `PaymentError` / `WebError::Unavailable`)

**Rules:**
- Recovery and admin redrive are operator/repair paths; direct enqueue is OK.
- Unique keys stay identical so they cannot double-run beside an in-flight
  outbox-driven job.

- [ ] **Step 1: Add RUNBOOK note**

Symptom “settlement job missing after Paid attempt” → check `forge_outbox` for
`job.enqueue_requested` / `payment.settled`; if pending, wait for relay; if
missing, use notification redrive (direct enqueue with
`payment:redrive:{notification_id}`).

- [ ] **Step 2: UPGRADING**

State Plan C adds no host migration; requires outbox migration 12 already
applied; payment settle now dual-writes domain + enqueue-request events.

- [ ] **Step 3: Commit** (only if human authorizes)

```bash
git add docs/ops/RUNBOOKS.md docs/UPGRADING.md
git commit -m "$(cat <<'EOF'
docs(jobs): document transactional enqueue operator path

EOF
)"
```

---

### Task 6: README + Spec Stage Pointer

**Files:**
- Modify: `docs/superpowers/README.md` (Plan C → this plan; Status **Planned**
  until implementation lands, then **Implemented**)
- Modify: `docs/superpowers/specs/2026-12-10-jobs-reliability-design.md` §14
  stage C cell to the plan path

- [ ] **Step 1: Update README Plan C cell** to
  `[plan](plans/2026-12-10-jobs-transactional-enqueue.md)` / Status **Planned**.

- [ ] **Step 2: Point §14 stage C** at the same file.

- [ ] **Step 3: Commit** (only if human authorizes)

```bash
git add docs/superpowers/README.md docs/superpowers/specs/2026-12-10-jobs-reliability-design.md docs/superpowers/plans/2026-12-10-jobs-transactional-enqueue.md
git commit -m "$(cat <<'EOF'
docs(jobs): publish Plan C transactional enqueue plan

EOF
)"
```

---

## Acceptance Matrix (Plan C)

| # | Scenario | Expectation |
|---|---|---|
| C1 | Encode blank `unique_key` | Error; no event |
| C2 | Relay delivers same event twice | One active job (`AlreadyPending` / unique) |
| C3 | Settle Paid in one tx | `payment.settled` + `job.enqueue_requested` both present; job appears after relay |
| C4 | Process crash after settle commit, before relay | Outbox row remains; relay later enqueues |
| C5 | Reconcile/refund happy path | Outbox request written; direct queue not required |
| C6 | `payment.settled` domain-only publish | Does **not** enqueue a job (handler removed) |
| C7 | Admin redrive | Direct enqueue still works with redrive unique key |

## Risks

| Risk | Likelihood | Mitigation |
|---|---|---|
| Dual outbox rows forgotten on one settle path | Med | Grep all `payment.settled` inserts; shared helper |
| Removing PaymentSettledHandler breaks tests | Med | Update host listener tests in Task 2 first |
| Reconcile still best-effort if no tx | Med | Durable outbox append immediately after transition; document residual ordering |
| Payload shape drift vs job handler | Low | Reuse existing settlement payload JSON |

## Out of Scope

- Migrating every module’s enqueue call sites
- Changing Admin HTTP `POST /admin/jobs` to outbox
- Scheduler fire → outbox (scheduler already durable via `next_fire_at`)
- New Prometheus series beyond existing job metrics
