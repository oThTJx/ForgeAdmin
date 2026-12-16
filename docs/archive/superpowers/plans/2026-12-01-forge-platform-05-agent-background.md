> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge Platform 05: Agent and Background Runtime Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver production-grade jobs, events, workflow adapters, observability, and an Agent runtime that can pause, approve, serialize, resume, stream, and trace without replaying completed side effects.

**Architecture:** Upgrade the job contract with unique/priority/delay semantics, add a transactional outbox and workflow adapter, rebuild the Agent contract as a versioned run-state machine, and implement it first through Rig. Use OTel as the common observability transport.

**Tech Stack:** Rust 1.85+, Tokio, PostgreSQL, Rig, serde, OpenTelemetry, optional Temporal SDK adapter, existing Forge Jobs/Agent crates.

**Spec:** [Forge Platform Foundation Design](../specs/2026-12-01-forge-platform-foundation-design.md)

## Global Constraints

- Jobs are at-least-once unless a handler explicitly declares stronger semantics.
- Unique pending jobs are enforced by the queue adapter, not only by caller logic.
- Workflow side effects run in idempotent Activities.
- Agent run-state formats are versioned; unknown major versions fail closed.
- Pending tool approvals survive serialization and cannot execute twice after resume.
- Prompt/tool content is redacted or omitted from traces by default.
- Forge Admin must build after every task.

## Review Focus

- Two workers enqueue the same unique job concurrently; exactly one pending job remains.
- A database commit succeeds but outbox publication fails; the outbox row remains recoverable.
- A tool approves successfully, the process dies before responding, and resume does not execute it twice.
- A resumed Agent with a changed tool schema fails safely instead of dispatching a different tool.
- A trace contains an API key, cookie, or private prompt even though content tracing is disabled.

---

### Task 1: Add Unique, Priority, And Delayed Jobs

**Files:**
- Create: `crates/contracts/forge-contracts/src/jobs/enqueue.rs`
- Modify: `crates/contracts/forge-contracts/src/jobs/mod.rs`
- Modify: `crates/runtime/forge-jobs/Cargo.toml`
- Modify: `crates/runtime/forge-jobs/src/queue.rs`
- Modify: `crates/runtime/forge-jobs/src/job.rs`
- Modify: `crates/runtime/forge-jobs/src/postgres.rs`
- Modify: `crates/runtime/forge-jobs/src/worker.rs`
- Create: `crates/runtime/forge-jobs/tests/unique_jobs.rs`
- Create: `crates/runtime/forge-jobs/tests/priority_delay.rs`
- Create: `crates/runtime/forge-jobs/tests/pg_unique_jobs.rs`

**Interfaces:**
- Consumes: current `JobEnvelope` and `JobQueue`.
- Produces:
  - `JobPriority(i32)`
  - `EnqueueOptions { priority, available_at, unique_key, enqueue_id }`
  - `JobQueue::enqueue_with(envelope, options) -> JobQueueFuture<EnqueueResult>`
  - `EnqueueResult::{Enqueued, AlreadyPending}`

The enqueue DTOs live in `forge-contracts::jobs`; `forge-jobs` re-exports them
and executes them.

- [x] **Step 1: Write uniqueness and ordering tests**

Assert:

- repeated unique key returns the existing pending job ID.
- a completed unique job allows a new job.
- a running unique job allows a new pending job unless `dedupe_running` is
  explicitly enabled.
- higher priority executes first among available jobs.
- future `available_at` jobs are not claimed.

- [x] **Step 2: Run and verify failure**

Run:

```bash
cargo test -p forge-jobs --test unique_jobs
cargo test -p forge-jobs --test priority_delay
```

Expected: FAIL.

- [x] **Step 3: Extend the contract**

Add options without overloading the payload. Persist priority, available time,
unique key, and enqueue ID.

- [x] **Step 4: Implement PostgreSQL indexing**

Create a partial unique index for pending unique jobs and index claims by
`(priority DESC, available_at, created_at)`.

- [x] **Step 5: Run tests**

Run the focused tests and the ignored PostgreSQL unique test when
`FORGE_DATABASE_URL` is available.

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/runtime/forge-jobs
git commit -m "feat: add unique priority and delayed jobs"
```

### Task 2: Add Domain Events And Transactional Outbox

**Files:**
- Create: `crates/contracts/forge-contracts/src/events/envelope.rs`
- Modify: `crates/contracts/forge-contracts/src/events/mod.rs`
- Modify: `crates/runtime/forge-events/Cargo.toml` (created below in this task)
- Create: `crates/runtime/forge-events/Cargo.toml`
- Create: `crates/runtime/forge-events/src/lib.rs`
- Create: `crates/runtime/forge-events/src/outbox.rs`
- Create: `crates/adapters/forge-data-postgres/src/outbox.rs`
- Create: `crates/runtime/forge-events/tests/outbox.rs`
- Create: `crates/runtime/forge-events/tests/admin_atomicity.rs`
- Modify: `Cargo.toml`
- Modify: `crates/adapters/forge-data-postgres/src/lib.rs`

**Interfaces:**
- Consumes: `UnitOfWork`, `Transaction`, job enqueue contract.
- Produces:
  - `EventEnvelope`
  - `OutboxStore`
  - `OutboxRelay`
  - `OutboxStore::append_in(tx, event)`
  - `OutboxRelay::publish_batch(limit) -> OutboxPublishReport`.

`EventEnvelope` is defined in `forge-contracts::events`; `forge-events` owns
publication behavior.

- [x] **Step 1: Write transactional outbox tests**

Assert:

- event row and business row commit together.
- rollback removes both.
- generated Admin CRUD with mandatory audit and outbox commits or rolls back all
  writes together.
- relay marks published only after successful consumer acknowledgement.
- duplicate relay after crash is idempotent.

- [x] **Step 2: Run and verify failure**

Run:

```bash
cargo test -p forge-events --test outbox
cargo test -p forge-events --test admin_atomicity
```

Expected: FAIL.

- [x] **Step 3: Implement event and outbox contracts**

Include event ID, name, version, occurred time, actor, trace context, payload,
and attempt count.

- [x] **Step 4: Implement the PostgreSQL store**

Use `FOR UPDATE SKIP LOCKED` for relay claims and a unique event ID to ensure
idempotent publication.

- [x] **Step 5: Run tests**

Run:

```bash
cargo test -p forge-events
cargo test -p forge-data-postgres --test pg_outbox -- --ignored
```

Expected: PASS when PostgreSQL is available; focused memory tests always PASS.

- [x] **Step 6: Commit**

```bash
git add Cargo.toml crates/runtime/forge-events crates/adapters/forge-data-postgres
git commit -m "feat: add transactional domain event outbox"
```

### Task 3: Add Workflow Contract And Temporal Adapter

**Files:**
- Create: `crates/contracts/forge-contracts/src/workflow/definition.rs`
- Create: `crates/contracts/forge-contracts/src/workflow/execution.rs`
- Modify: `crates/contracts/forge-contracts/src/workflow/mod.rs`
- Modify: `crates/runtime/forge-workflow/Cargo.toml` (created below in this task)
- Create: `crates/runtime/forge-workflow/Cargo.toml`
- Create: `crates/runtime/forge-workflow/src/lib.rs`
- Create: `crates/runtime/forge-workflow/src/manager.rs`
- Create: `crates/runtime/forge-workflow/src/activity.rs`
- Create: `crates/adapters/forge-workflow-temporal/Cargo.toml`
- Create: `crates/adapters/forge-workflow-temporal/src/lib.rs`
- Create: `crates/runtime/forge-workflow/tests/contract.rs`
- Create: `crates/adapters/forge-workflow-temporal/tests/adapter.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: job/event/trace contracts.
- Produces:
  - `WorkflowDefinition`
  - `ActivityDefinition`
  - `WorkflowEngine`
  - `WorkflowHandle`
  - `TemporalWorkflowEngine`.

Workflow/activity DTOs and engine traits live in `forge-contracts::workflow`;
`forge-workflow` provides runtime helpers.

- [x] **Step 1: Write contract tests**

Test start, query status, signal, cancel, complete, fail, and activity retry.
Mark activities with a required idempotency class.

- [x] **Step 2: Run and verify failure**

Run:

```bash
cargo test -p forge-workflow --test contract
cargo test -p forge-workflow-temporal --test adapter
```

Expected: FAIL.

- [x] **Step 3: Implement engine-neutral contracts**

Do not leak Temporal types through the public workflow contract. Workflow state
contains only serializable Forge values.

- [x] **Step 4: Implement the Temporal adapter**

Map Forge workflow IDs, task queues, activities, cancellation, and failures to
Temporal. Reject non-idempotent activities when retry is enabled.

- [x] **Step 5: Run focused tests**

Run the contract and adapter tests.

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add Cargo.toml crates/runtime/forge-workflow crates/adapters/forge-workflow-temporal
git commit -m "feat: add workflow contract and temporal adapter"
```

### Task 4: Unify Trace Context And OTel Export

**Files:**
- Modify: `crates/runtime/forge-obs/src/lib.rs`
- Create: `crates/runtime/forge-obs/src/context.rs`
- Create: `crates/runtime/forge-obs/src/redaction.rs`
- Create: `crates/runtime/forge-obs/src/tracing_bridge.rs`
- Modify: `crates/runtime/forge-web/src/request.rs`
- Create: `crates/runtime/forge-web/src/request_context.rs`
- Modify: `crates/runtime/forge-jobs/src/queue.rs`
- Modify: `crates/runtime/forge-agent/src/trace.rs`
- Create: `crates/runtime/forge-obs/tests/redaction.rs`
- Create: `crates/runtime/forge-obs/tests/propagation.rs`

**Interfaces:**
- Consumes: `TraceContext`, W3C trace propagation.
- Produces:
  - `TraceContext { trace_id, span_id, sampled, traceparent }`
  - `TraceContext::from_headers`
  - `TraceContext::inject_headers`
  - `Redactor`
  - `TracingTraceSink`.

- [x] **Step 1: Write propagation/redaction tests**

Test:

- HTTP -> job -> worker preserves the same trace ID.
- invalid `traceparent` creates a root trace.
- cookies, passwords, API keys, and configured secret fields are redacted.
- prompt content is omitted when `trace_content=false`.

- [x] **Step 2: Run and verify failure**

Run:

```bash
cargo test -p forge-obs --test propagation
cargo test -p forge-obs --test redaction
```

Expected: FAIL.

- [x] **Step 3: Implement the trace context**

Use W3C field names and OTel TracerProvider. Do not invent a Forge-only wire
trace format.

- [x] **Step 4: Bridge all TraceSinks and job envelopes**

Persist trace context in queue/outbox records and restore it before handler/
worker/Agent spans.

- [x] **Step 5: Run tests**

Run: `cargo test -p forge-obs -p forge-jobs -p forge-agent`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/runtime/forge-obs crates/runtime/forge-web crates/runtime/forge-jobs crates/runtime/forge-agent
git commit -m "feat: propagate and export forge trace context"
```

### Task 5: Validate Rig Fit Before Freezing RunState

**Files:**
- Modify: `crates/adapters/forge-agent-rig/Cargo.toml`
- Modify: `crates/adapters/forge-agent-rig/src/lib.rs`
- Create: `crates/adapters/forge-agent-rig/tests/fit.rs`
- Create: `docs/superpowers/experiments/2026-12-01-rig-fit.md`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: Rig `AgentRun`, Forge tool/approval/trace requirements.
- Produces:
  - `RigFitReport { run_state_mappable, approval_mappable, streaming_mappable, tracing_mappable, blockers }`
  - A named decision: `adopt-rig`, `wrap-rig-with-ledger`, or `reject-rig`.

- [x] **Step 1: Encode the required scenarios as tests**

Map Rig state for model call, tool call, approval pause, resume, cancellation,
usage, and trace. Assert which cases can round-trip without provider objects.

- [x] **Step 2: Run and verify the initial adapter does not exist**

Run: `cargo test -p forge-agent-rig --test fit`

Expected: FAIL because the adapter crate does not exist.

- [x] **Step 3: Implement a throwaway adapter spike**

Add minimal code sufficient to compile the fit tests. Do not expose unstable
types publicly.

- [x] **Step 4: Record the fit report**

For each required capability, record the exact Rig type/function, the Forge
target, and any blocker. Choose one of:

- `adopt-rig`: Rig state is the implementation source.
- `wrap-rig-with-ledger`: Rig handles the loop; Forge persists execution
  claims separately.
- `reject-rig`: Rig cannot supply the run-state semantics required by the
  design.

- [x] **Step 5: Run the fit tests**

Run: `cargo test -p forge-agent-rig --test fit`

Expected: PASS for the selected path.

- [x] **Step 6: Commit**

```bash
git add Cargo.toml crates/adapters/forge-agent-rig docs/superpowers/experiments/2026-12-01-rig-fit.md
git commit -m "spike: validate rig agent run compatibility"
```

### Task 6: Replace Agent Prototype State With Versioned RunState

**Files:**
- Create: `crates/contracts/forge-contracts/src/agent/run_state/mod.rs`
- Create: `crates/contracts/forge-contracts/src/agent/run_state/step.rs`
- Create: `crates/contracts/forge-contracts/src/agent/run_state/approval.rs`
- Create: `crates/contracts/forge-contracts/src/agent/run_state/tool_ledger.rs`
- Create: `crates/contracts/forge-contracts/src/agent/run_state/store.rs`
- Create: `crates/contracts/forge-contracts/src/agent/model.rs`
- Create: `crates/contracts/forge-contracts/src/agent/error.rs`
- Modify: `crates/contracts/forge-contracts/src/agent/mod.rs`
- Create: `crates/runtime/forge-agent/src/model.rs`
- Modify: `crates/runtime/forge-agent/src/lib.rs`
- Modify: `crates/runtime/forge-agent/Cargo.toml`
- Modify: `crates/runtime/forge-agent/src/runner.rs`
- Modify: `crates/runtime/forge-agent/src/checkpoint.rs`
- Create: `crates/runtime/forge-agent/tests/run_state.rs`
- Create: `crates/runtime/forge-agent/tests/durable_resume.rs`

**Interfaces:**
- Consumes: trace context, usage, approval and cancellation contracts.
- Produces:
  - `AGENT_RUN_FORMAT: u32`
  - `AgentRunState`
  - `AgentRunStatus`
  - `AgentStep::{CallModel, CallTools, AwaitApproval, Done, Failed, Cancelled}`
  - `ToolExecutionRecord`
  - `ToolExecutionStatus`
  - `ToolExecutionLedger`
  - `forge_contracts::agent::{ModelRequest, ModelResponse, ModelGateway}`
  - `AgentContractError`
  - `forge_contracts::agent::AgentRunStore`.

- [x] **Step 1: Write state-machine tests**

Test:

- invalid transition fails.
- completed step is not replayed.
- pending model call is re-emitted without consuming a turn.
- unknown format fails deserialize.
- usage, turn, trace, and metadata round-trip.

- [x] **Step 2: Run and verify failure**

Run:

```bash
cargo test -p forge-agent --test run_state
cargo test -p forge-agent --test durable_resume
```

Expected: FAIL.

- [x] **Step 3: Implement AgentRunState**

Define serializable run-state, model-gateway, store, tool-ledger, and contract
error types in `forge-contracts::agent`; the Agent runtime re-exports them and
implements behavior. Provider-specific errors are converted at the runtime
boundary and never appear in the persistent envelope.

Persist:

- format version.

- run/conversation IDs.

- status.

- turn.

- original input.

- messages.

- usage.

- deadline.

- pending model call.

- pending tool calls.

- approval state.

- tool execution ledger.

- guardrail results.

- trace context.

- metadata.

- [x] **Step 4: Implement durable store contract**

Provide memory and file stores for tests and the store contract used by the
PostgreSQL task later in this plan.

- [x] **Step 5: Run tests**

Run: `cargo test -p forge-agent`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add crates/runtime/forge-agent
git commit -m "feat: add versioned durable agent run state"
```

### Task 7: Add Approvals, Guardrails, Streaming, And Run Context

**Files:**
- Create: `crates/runtime/forge-agent/src/run_context.rs`
- Create: `crates/runtime/forge-agent/src/approval.rs`
- Create: `crates/runtime/forge-agent/src/guardrail.rs`
- Create: `crates/runtime/forge-agent/src/stream.rs`
- Create: `crates/runtime/forge-agent/src/memory.rs`
- Create: `crates/runtime/forge-agent/src/handoff.rs`
- Modify: `crates/runtime/forge-agent/src/tool.rs`
- Create: `crates/runtime/forge-agent/tests/approvals.rs`
- Create: `crates/runtime/forge-agent/tests/guardrails.rs`
- Create: `crates/runtime/forge-agent/tests/streaming.rs`

**Interfaces:**
- Consumes: `AgentRunState`.
- Produces:
  - `AgentRunContext<Deps>`
  - `ToolApproval`
  - `ToolApprovalDecision`
  - `Guardrail`, `GuardrailResult`
  - `AgentStreamEvent`
  - `ConversationMemory`
  - `Handoff`.

- [x] **Step 1: Write approval tests**

Test:

- tool requiring approval pauses at `AwaitApproval`.
- approve once can continue.
- reject yields a tool result and no execution.
- serialize after approval; a checkpointed successful result is returned without
  executing the tool again.
- an `InFlight` record after crash resumes as `Unknown`; an idempotent tool may
  retry, a non-idempotent tool requires recovery.
- a changed tool identity or schema fails closed.

- [x] **Step 2: Write guardrail/stream tests**

Test input/output/tool guardrails, redaction, stream ordering, cancellation, and
duplicate event suppression.

- [x] **Step 3: Run and verify failure**

Run:

```bash
cargo test -p forge-agent --test approvals
cargo test -p forge-agent --test guardrails
cargo test -p forge-agent --test streaming
```

Expected: FAIL.

- [x] **Step 4: Implement approval and guardrail state**

Persist decisions by stable tool call ID. Do not infer approval from tool name
alone.

- [x] **Step 5: Implement run context and memory**

The context includes typed deps, usage, deadline, cancellation, retry, approval,
run/conversation IDs, trace, and message history.

- [x] **Step 6: Run tests**

Run the three focused suites.

Expected: PASS.

- [x] **Step 7: Commit**

```bash
git add crates/runtime/forge-agent
git commit -m "feat: add approvals guardrails and streaming agent runtime"
```

### Task 8: Add PostgreSQL AgentRunStore And Tool Ledger

**Files:**
- Create: `crates/adapters/forge-agent-postgres/Cargo.toml`
- Create: `crates/adapters/forge-agent-postgres/src/lib.rs`
- Create: `crates/adapters/forge-agent-postgres/src/schema.rs`
- Create: `crates/adapters/forge-agent-postgres/src/store.rs`
- Create: `crates/adapters/forge-agent-postgres/tests/store.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: `AgentRunStore`, `ToolExecutionLedger`.
- Produces:
  - `PgAgentRunStore`
  - `AgentRunClaim`
  - `ToolExecutionClaim`.

- [x] **Step 1: Write persistence tests**

Assert serialized state round-trip, optimistic version update, tool claim
uniqueness by call ID, and restart recovery from `InFlight` to `Unknown`.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-agent-postgres --test store`

Expected: FAIL.

- [x] **Step 3: Implement the store**

Persist the run envelope and tool ledger atomically. Claim a tool with
`INSERT ... ON CONFLICT DO NOTHING RETURNING` semantics and reject duplicate
execution claims. Add idempotent schema SQL for run state, run versions, and
tool execution records.

- [x] **Step 4: Run tests**

Run the focused tests and the ignored PostgreSQL integration test when
`FORGE_DATABASE_URL` is present.

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/adapters/forge-agent-postgres
git commit -m "feat: persist agent runs and tool execution claims"
```

### Task 9: Add Final Rig Adapter

**Files:**
- Create: `crates/adapters/forge-agent-rig/Cargo.toml`
- Create: `crates/adapters/forge-agent-rig/src/lib.rs`
- Create: `crates/adapters/forge-agent-rig/src/model.rs`
- Create: `crates/adapters/forge-agent-rig/src/tool.rs`
- Create: `crates/adapters/forge-agent-rig/tests/adapter.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: `forge-agent` contracts, Rig `AgentRun`.
- Produces:
  - `RigAgentAdapter`
  - `RigModelGateway`
  - `RigToolBridge`
  - `RigRunMapping`.

- [x] **Step 1: Write adapter conformance tests**

Run the same persistence, tool call, usage, streaming, and approval suite against
Rig-driven execution.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-agent-rig --test adapter`

Expected: FAIL.

- [x] **Step 3: Map Rig state to Forge state**

Keep provider response metadata opaque. Do not serialize provider client types.
Map Rig `CallModel`, `CallTools`, and completion states into Forge `AgentStep`.

- [x] **Step 4: Implement tool identity checks**

Record the advertised tool set and validate pending calls against it on resume.

- [x] **Step 5: Run tests**

Run: `cargo test -p forge-agent-rig --test adapter`

Expected: PASS.

- [x] **Step 6: Commit**

```bash
git add Cargo.toml crates/adapters/forge-agent-rig
git commit -m "feat: integrate rig as first agent engine"
```

### Task 10: Add Langfuse/OTLP Integration

**Files:**
- Create: `crates/adapters/forge-obs-langfuse/Cargo.toml`
- Create: `crates/adapters/forge-obs-langfuse/src/lib.rs`
- Create: `crates/adapters/forge-obs-langfuse/src/config.rs`
- Create: `crates/adapters/forge-obs-langfuse/tests/export.rs`
- Modify: `crates/runtime/forge-obs/Cargo.toml`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: Forge OTel trace context and redaction policy.
- Produces:
  - `LangfuseOtlpConfig`
  - `install_langfuse_otlp(config) -> Result<(), ObsError>`
  - normalized GenAI span attributes for Agent/model/tool/guardrail events.

- [x] **Step 1: Write exporter tests**

Use an in-memory span exporter and assert:

- run/model/tool/guardrail relationships.
- token usage and model metadata.
- trace/span propagation.
- configured secret fields are redacted.
- prompt/tool content is omitted by default.

- [x] **Step 2: Run and verify failure**

Run: `cargo test -p forge-obs-langfuse --test export`

Expected: FAIL.

- [x] **Step 3: Implement the OTLP integration**

Use the standard OTel exporter. Do not implement Langfuse's ingestion database or
product UI. Map Forge spans to OTel GenAI attributes and retain Forge-specific
attributes under `forge.*`.

- [x] **Step 4: Run tests**

Run: `cargo test -p forge-obs-langfuse`

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add Cargo.toml crates/runtime/forge-obs/Cargo.toml crates/adapters/forge-obs-langfuse
git commit -m "feat: add langfuse otlp integration"
```

### Task 11: Add Agent And Background Conformance

**Files:**
- Create: `crates/testing/forge-conformance/src/lib.rs`
- Create: `crates/testing/forge-conformance/src/jobs.rs`
- Create: `crates/testing/forge-conformance/src/agent.rs`
- Create: `crates/testing/forge-conformance/src/observability.rs`
- Modify: `Cargo.toml`
- Modify: `scripts/ci.sh`
- Modify: `CHANGELOG.md`

**Interfaces:**
- Consumes: job, Agent, observability, and adapter factories from Tasks 1-10.
- Produces: `run_job_conformance`, `run_agent_conformance`, and
  `run_observability_conformance`, each returning structured evidence for CI.

- [x] **Step 1: Add reusable conformance suites**

Expose test functions that accept adapter factories and return structured
reports.

- [x] **Step 2: Run conformance for memory/PostgreSQL jobs, Rig Agent, and OTel**

Run:

```bash
cargo test -p forge-conformance --test jobs
cargo test -p forge-conformance --test agent
cargo test -p forge-conformance --test observability
```

Expected: PASS.

- [x] **Step 3: Wire CI**

Add the focused and conformance suites to `scripts/ci.sh`; PostgreSQL tests stay
ignored without `FORGE_DATABASE_URL`.

- [x] **Step 4: Commit**

```bash
git add Cargo.toml crates/testing/forge-conformance scripts/ci.sh CHANGELOG.md
git commit -m "test: add background and agent conformance suites"
```




