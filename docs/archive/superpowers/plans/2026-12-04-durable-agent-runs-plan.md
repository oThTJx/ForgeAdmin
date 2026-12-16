> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Durable Agent Runs Implementation Plan (Plan 5 / 0.5)

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` in this session. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Support business agents — case analysis, batch review, long-running investigations — as durable, resumable, reviewable **Runs** on the same kernel the assistant uses, without forcing AI into projects that do not need it.

**Architecture:** A Run is a persisted state machine (`RunStore`) whose steps execute as activities through `forge-workflow` (Temporal adapter) or a local runner. Steps call capabilities with the same `ModuleContext`, policy, idempotency, and audit as the assistant. Artifacts go to object storage with citations; human review suspends and resumes the run. Everything is behind feature `agent-run` and profile section `[agent.runs]`.

**Tech Stack:** Rust 1.85+, Tokio, Postgres/sqlx, `forge-workflow` (+ Temporal adapter), object storage, serde, `forge-obs`.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md` (Agent Substrate: Execution modes, Pluggability)

**Depends on:** Plan 1 (capability contracts), Plan 2 (modules, migrations,
metrics), Plan 3A (`ModelGateway`), Plan 3B Tasks 8–13 (assistant, tool sources,
KB retrieval), and Plan 4A (capability tool adapter). Do not start before the 0.3
assistant checkpoints pass.

**Status:** **Done** (0.5). The product host executes case-analysis runs,
persists dedupe in Postgres, writes artifacts to the configured object store,
and reconstructs pending reviews from run checkpoints after restart.

## Global Constraints

- Feature `agent-run`, off by default; profile section `[agent.runs]` is the authority.
- Every step is checkpointed; a crash resumes without repeating completed side effects.
- Orchestration belongs to `forge-workflow` / the local runner; the kernel never owns a DAG.
- Steps are capabilities: same authorization, idempotency, audit, and tracing as assistant tools.
- Artifacts are tenant-scoped, versioned, and cited; no cross-tenant reads.
- Regulated flows require a review checkpoint before finalize.
- No multi-agent swarms, no code execution, no free SQL.
- Every behavior change starts with a failing test.

## Review Focus

- Killing the process mid-step resumes without a duplicate side effect.
- A duplicate trigger creates exactly one run.
- Approving a review twice transitions once.
- An artifact is unreachable from another tenant.
- Feature-off builds contain no run route, table, or dependency.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Step retries duplicate writes | High | Capability idempotency key per (run, step, attempt) |
| Run state drifts from workflow state | High | Single writer: the workflow owns transitions; store is a projection |
| Artifact leakage across tenants | High | Object key prefixed by tenant + policy check on read |
| Long runs accumulate cost | Med | Per-run token/time budget; cancellation; retention policy |
| Feature creep into the kernel | Med | Kernel exposes only step execution; DAG lives outside |

## Open Questions

- Temporal is the default durable engine; the local runner is for dev and CI. No
  second workflow engine is added.
- Do runs need scheduling in 0.5, or is event/API trigger enough? Decided:
  event/API first, cron in 0.5 tail.

---

### Task 1: Run Contract, State Machine, and Store

**Files:**
- Create: `crates/contracts/forge-contracts/src/run/{mod.rs,state.rs,store.rs}`
- Create: `crates/runtime/forge-run/{Cargo.toml,src/lib.rs,src/pg.rs,src/state.rs}`
- Modify: `Cargo.toml`, `apps/forge-admin/server/Cargo.toml` (feature `agent-run`)
- Test: `crates/runtime/forge-run/tests/state_machine.rs`

**Interfaces:**

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus { Pending, Running, WaitingReview, Succeeded, Failed, Cancelled }

pub struct RunId(pub String);
pub struct ArtifactRef { pub id: String, pub name: String, pub version: u32 }
pub struct NewRun {
    pub kind: String,
    pub input: serde_json::Value,
    pub created_by: forge_kernel::core::Identity,
    pub tenant: Option<forge_kernel::core::TenantId>,
}
pub enum RunError {
    NotFound,
    IllegalTransition { from: RunStatus, to: RunStatus },
    Conflict(String),
}

pub struct AgentRun {
    pub id: RunId,
    pub kind: String,
    pub status: RunStatus,
    pub input: serde_json::Value,
    pub current_step: u32,
    pub artifacts: Vec<ArtifactRef>,
    pub created_by: forge_kernel::core::Identity,
    pub tenant: Option<forge_kernel::core::TenantId>,
}

pub trait RunStore: Send + Sync {
    fn create(&self, run: NewRun) -> Result<RunId, RunError>;
    fn load(&self, id: &RunId) -> Result<AgentRun, RunError>;
    fn transition(&self, id: &RunId, expected: RunStatus, next: RunStatus) -> Result<(), RunError>;
    fn checkpoint(&self, id: &RunId, step: u32, output: serde_json::Value) -> Result<(), RunError>;
}
```

- Illegal transitions (Succeeded → Running, Cancelled → Running) fail closed.
- `created_by` is the initiating principal; runs never escalate to system.

- [x] **Step 1: Write the failing transition test**

Assert `Pending → Running → WaitingReview → Running → Succeeded` works, and
`Cancelled → Running` / `Succeeded → Running` return `IllegalTransition`.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-run --test state_machine`
Expected: FAIL (crate missing).

- [x] **Step 3: Implement state machine and Postgres store**

One table `agent_run` + `agent_run_step`; transitions use `UPDATE ... WHERE status = $expected`.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-run`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/contracts crates/runtime/forge-run Cargo.toml apps
git commit -m "feat: durable run contract and state machine"
```

### Task 2: Step Executor and Local Runner

**Files:**
- Create: `crates/runtime/forge-run/src/step.rs`, `src/local.rs`
- Modify: `src/lib.rs`
- Test: `crates/runtime/forge-run/tests/executor.rs`

**Interfaces:**

```rust
pub trait RunStep: Send + Sync {
    fn name(&self) -> &'static str;
    fn execute<'a>(&'a self, ctx: &'a ModuleContext, input: serde_json::Value)
        -> Pin<Box<dyn Future<Output = Result<StepOutput, StepError>> + Send + 'a>>;
}

pub struct StepOutput {
    pub output: serde_json::Value,
    pub next: Option<String>,
    pub artifacts: Vec<NewArtifact>,
}
```

- Local runner executes steps in order with retry (3) and checkpoint after each
  success; idempotency key = `run:{id}:step:{name}:{attempt}`.

- [x] **Step 1: Write the failing executor test**

A step that fails twice then succeeds runs three times; completed steps are not
re-executed after a simulated restart.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-run --test executor`
Expected: FAIL.

- [x] **Step 3: Implement executor and local runner**

- [x] **Step 4: Verify**

Run: `cargo test -p forge-run`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-run
git commit -m "feat: step executor with checkpointed retries"
```

### Task 3: Workflow Adapter for Durable Execution

**Files:**
- Create: `crates/runtime/forge-run/src/workflow.rs`
- Create: `crates/adapters/forge-workflow-temporal/src/run.rs`
- Modify: `crates/adapters/forge-workflow-temporal/src/lib.rs`
- Test: `crates/runtime/forge-run/tests/workflow_adapter.rs`

**Interfaces:**
- `RunWorkflow` maps each `RunStep` to a workflow activity; the workflow owns
  transitions, the store is a projection.
- Feature `agent-run-temporal` enables the adapter; without it the local runner
  remains the only engine.

- [x] **Step 1: Write the failing adapter test**

With a stub workflow engine, a two-step run produces two activity calls and a
single `Succeeded` transition; a workflow retry does not duplicate the step.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-run --features agent-run-temporal --test workflow_adapter`
Expected: FAIL.

- [x] **Step 3: Implement the adapter**

Reuse the existing `forge-workflow` trait; do not add a second workflow engine.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-run --features agent-run-temporal`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-run crates/adapters/forge-workflow-temporal
git commit -m "feat: run workflow adapter"
```

### Checkpoint: after Tasks 1–3

- [x] State machine, executor, and adapter suites pass
- [x] Crash/restart simulation resumes without duplicate effects
- [x] Human review of the run boundary before artifacts and review UI

### Task 4: Artifacts and Citations

**Files:**
- Create: `crates/runtime/forge-run/src/artifact.rs`
- Modify: `crates/runtime/forge-storage` (reuse object store; no new driver)
- Test: `crates/runtime/forge-run/tests/artifacts.rs`

**Interfaces:**
- `NewArtifact { name, kind, bytes, citations: Vec<Citation> }`.
- Object key: `run/{tenant}/{run_id}/{artifact_id}/{version}`; reads check tenant
  and permission before signing.

- [x] **Step 1: Write the failing artifact tests**

Two runs in different tenants produce isolated keys; a cross-tenant read is
`forbidden`; a citation carries path + version.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-run --test artifacts`
Expected: FAIL.

- [x] **Step 3: Implement artifact store and citation model**

- [x] **Step 4: Verify**

Run: `cargo test -p forge-run`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-run crates/runtime/forge-storage
git commit -m "feat: tenant-scoped run artifacts"
```

### Task 5: Review Queue and Approval Resume

**Files:**
- Create: `crates/runtime/forge-run/src/review.rs`
- Modify: `crates/runtime/forge-run/src/state.rs`
- Test: `crates/runtime/forge-run/tests/review.rs`

**Interfaces:**
- `ReviewItem { run_id, step, proposed_artifact, assignee_scope }`.
- Approve/reject transitions the run; duplicate approval is a no-op; rejection
  routes to `Failed` with a reason.

- [x] **Step 1: Write the failing review test**

A run pauses at `review`; approving resumes to the next step exactly once;
approving twice changes nothing; rejecting ends `Failed`.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-run --test review`
Expected: FAIL.

- [x] **Step 3: Implement review queue and transitions**

- [x] **Step 4: Verify**

Run: `cargo test -p forge-run`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-run
git commit -m "feat: review checkpoint for durable runs"
```

### Task 6: Triggers and Deduplication

**Files:**
- Create: `crates/runtime/forge-run/src/trigger.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs` (route + feature gate)
- Test: `crates/runtime/forge-run/tests/triggers.rs`

**Interfaces:**
- `POST /admin/runs` `{kind, input, dedupe_key?}` starts a run.
- Event trigger subscribes to a capability event; cron trigger uses the existing
  scheduler.
- `dedupe_key` unique per kind: duplicate trigger returns the existing run id.

- [x] **Step 1: Write the failing trigger test**

Two identical `dedupe_key` requests create one run; a feature-off host returns
404; an unauthorized principal gets 403.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --features agent-run --test triggers`
Expected: FAIL.

- [x] **Step 3: Implement triggers and dedupe**

- [x] **Step 4: Verify**

Run: `cargo test -p forge-run -p forge-admin-server --features agent-run`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-run apps/forge-admin
git commit -m "feat: run triggers with deduplication"
```

### Checkpoint: after Tasks 4–6

- [x] Artifacts, review, and triggers pass
- [x] Feature-off builds have no run routes or tables
- [x] Human review before the case-analysis tracer

### Task 7: Case-Analysis Tracer Module

**Files:**
- Create: `crates/modules/forge-module-case-analysis/{Cargo.toml,src/lib.rs}`
- Create: `crates/modules/forge-module-case-analysis/tests/run.rs`
- Modify: `Cargo.toml`, `modules.toml`, `bundles/*.bundle.toml` (sample profile only)

**Interfaces:**
- Steps: `ingest`, `extract`, `retrieve`, `draft`, `review`, `finalize`.
- Capabilities: `case.extract` (Command), `case.draft` (Command), `case.report`
  (Query). Retrieval uses the 0.4 knowledge source.
- `finalize` is blocked until `review` approves.

- [x] **Step 1: Write the failing end-to-end test**

Upload a fixture case, run to `WaitingReview`, assert a draft artifact with
citations; approve; assert a finalized artifact; reject; assert `Failed`.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-module-case-analysis`
Expected: FAIL.

- [x] **Step 3: Implement the module and run definition**

- [x] **Step 4: Verify**

Run: `cargo test -p forge-module-case-analysis -p forge-run`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/modules/forge-module-case-analysis Cargo.toml modules.toml bundles
git commit -m "feat: case-analysis durable run tracer"
```

### Task 8: Evals, Retention, and Operations

**Files:**
- Create: `scripts/agent-eval/case-analysis/*.json`
- Create: `apps/forge-admin/server/src/ops/run_retention.rs`
- Modify: `docs/ops/BACKUP.md` (run/artifact retention)
- Test: `crates/runtime/forge-run/tests/retention.rs`

**Interfaces:**
- Golden runs assert step sequence, artifact citations, and review transitions.
- Retention: completed runs kept N days; artifacts follow the object-store policy;
  failed runs keep the step log for debugging.
- Metrics: run duration, step retries, review latency, cost per run.

- [x] **Step 1: Write the failing retention test**

An expired run is purged with its artifacts; a failed run retains its trace.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-run --test retention`
Expected: FAIL.

- [x] **Step 3: Implement eval harness and retention job**

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-run && powershell -File scripts/e2e-platform-foundation.ps1`
Expected: PASS. *(e2e-platform-foundation deferred with workspace `--all-features` Windows OOM policy; package suites green)*

- [x] **Step 5: Commit**

```bash
git add scripts/agent-eval apps/forge-admin docs/ops crates/runtime/forge-run
git commit -m "feat: run evals, retention, and operations"
```

### Final Checkpoint (0.5)

- [x] Case-analysis tracer runs end to end through the product host
- [x] Crash/restart and duplicate-trigger tests pass against durable dedupe
- [x] Feature-off build has zero run routes, tables, or dependencies
- [x] Docs cover run lifecycle, retention, and the capability/tool contract
- **Honesty:** host feature `agent-run` enables `forge-run/postgres` and binds
  `RunsGateway` + `SharedRunStore` with `PgRunStore` (`wiring/ai.rs`); schema is
  ensured at bind via `SCHEMA_SQL`. Retention uses `RunLifecycleStore` (memory or
  PG). `CaseAnalysisTracer::with_store` accepts any `RunStore`. Live
  `tests/pg_store.rs` soft-skips without `FORGE_DATABASE_URL`. Platform e2e /
  full workspace all-features tests now pass with live Postgres; the remaining
  release gate caveat is external RustSec advisory fetch availability.
