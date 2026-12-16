> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# AI Assistant Hardening Phase 0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:executing-plans` to implement this plan task-by-task in this
> session (inline; no subagents unless the user asks). Steps use checkbox
> (`- [ ]`) syntax for tracking.

**Goal:** Make Phase 0 a truthful kernel: one end-to-end turn carries the
profile's system prompt and history, streams, pauses for approval, reconnects,
survives a restart, and emits exactly one terminal event. The tasks below remove
the nine blockers that currently prevent that scenario.

**Architecture:** Keep the existing `AgentRunState` + pure `reduce` +
lease/outbox design. The plan is organised by the four contracts of the design
(Context, Durability, Governance, Surface), not by defect number. Tasks 1–11
make each contract truthful; Checkpoint E adds the memory walking skeleton, and
Checkpoint F is the host-level Phase 0 release gate. No new runtime, no
second state store, no dual-read.

**Tech Stack:** Rust 2021, Axum, SQLx/PostgreSQL, React 19 + TanStack Query +
Vitest.

**Spec:** `docs/superpowers/specs/2026-12-10-ai-assistant-hardening-design.md`

## Execution Status (2026-12-11)

- Plans A–D implementation is on `master` (merged from
  `feature/ai-assistant-hardening-p0`); Task 1–11 and Checkpoints A–E are
  present. Treat plan checkboxes as history, not a re-run queue.
- `OutcomeUnknown` commits terminal `RunFailed{outcome_unknown}` and clears
  `active_run_id`; automatic resume does **not** select it; explicit
  reconcile/abandon remains.
- B11 (`If-Match` / `ETag` / `version_conflict`) and B12 (SSE `id` /
  `Last-Event-ID` / `gap` / `ping` / `stream_timeout`, approval non-terminal)
  are landed. `POST /connections/{id}/test` no longer claims auth from secret
  presence; egress URL is validated; live provider I/O probe remains skipped.
- Checkpoint E is the memory walking skeleton; **Checkpoint F** (PostgreSQL +
  process kill + SSE `?after=` reconnect) is still the open P0 release gate.
  Do **not** treat `apps/forge-admin/server/tests/assistant_runtime.rs` as F —
  that file is OpenAPI/fixture smoke only. F belongs in a dedicated host test
  (proposed: `apps/forge-admin/server/tests/assistant_checkpoint_f.rs`).
- `finish_turn` has been removed from the store trait and both implementations.

## Global Constraints

- One state machine: `forge_contracts::agent::AgentRunState`; no assistant-run
  status enum.
- Run-state changes are additive `#[serde(default)]` fields; `AGENT_RUN_FORMAT`
  stays 2 and old JSON must deserialize.
- Migrations are append-only fragments; never renumber existing fragments.
Assistant next fragment id is **8** (after `assistant-run-seq` fragment 7); AI Module
next fragment id is **2** (after control-plane fragment 1).
- No silent fallback: missing budget policy, unapplied prompt, unknown
  conformance, and tenant mismatch fail with a stable code.
- Tenant comes from `Identity`/`AssistantAuthority`, never from model args.
- Every behavior change starts with a failing test; run the focused crate test
  before moving on.
- Do not commit unless the user explicitly asks.
- Phase 0 locks (from design open questions): `run_timeout` default = 30
  minutes; history budget = 40 messages / 32 000 chars (no token budget); AI
  Admin remains platform-wide for now; docs must state `module-ai` is a Cargo
  feature (Admin default) rather than implying runtime opt-in alone.

## Review Focus

- A provider takes 3 s to emit the first token: the run must not be
  `ModelInterrupted`.
- Turn 2 must see turn 1's user/assistant messages and the same system prompt.
- Two host instances writing events for one run must never emit duplicate
  `seq`.
- A worker killed mid-model-call must resume through `Recover`; a killed tool
  call must become `ToolUnknown`.
- A run with no matching budget policy must fail before provider I/O.

## Risks

| Risk | Mitigation |
|------|------------|
| Contract field additions break exact-JSON fixtures | Additive `serde(default)`; update fixtures only where they assert exact output |
| `commit_terminal` races a replayed driver | Single transaction + idempotent guard on `active_run_id`/terminal event |
| Event counter migration on a live DB | Backfill `assistant_run_seq` from `MAX(seq)`; `CREATE TABLE IF NOT EXISTS` |
| Recovery resumes a run already being driven | `resume_run` lease acquisition is the fence; retry/conflict is logged, not fatal |
| Frontend parser rewrite regresses fallback polling | Keep `followAssistantEvents` API; add tests for both SSE and JSON paths |

## Program Map

| Phase | Capability | Plan | Status |
|---|---|---|---|
| **P0 Truthful Kernel** | context + durability + governance truth + surface contract | this file (Plan A) | Implemented on branch; `master` A1–A8 only |
| **P1 Governed Capabilities** | retry/fallback, conformance, TOCTOU, guardrails, KB, tenant/egress, MCP, retention, eval CI | `2026-12-10-ai-assistant-governance.md` (Plan B) | Implemented on branch; review/merge gate |
| **P2 Product Surface** | conversations, actions, citations, cost, feedback, markdown | `2026-12-10-ai-assistant-experience.md` (Plan C) | Implemented on branch; review/merge gate |
| **P3 Operational Excellence** | SLOs, load/chaos, recovery drills, conformance CI, upgrades | `2026-12-10-ai-assistant-operations.md` (Plan D) | D1/D2 after P0; D3–D6 after B10 |

## Definition of Done

Checkpoint E is the memory-store acceptance harness; Checkpoint F is the
release gate. Phase 0 is done only when this scenario is
green end-to-end:

1. accept a turn with `system_prompt` and two prior messages;
2. the first model request contains `System + prior user/assistant + current
   user`;
3. the model streams at least two deltas; the client sees them before terminal;
4. a tool call pauses for approval; approval executes it exactly once;
5. the client reconnects from `lastSeq` without duplicate text;
6. the worker is dropped mid-model-call, a new service instance resumes the run
   through `Recover`, and the run reaches one terminal status;
7. the conversation history contains each message once, and the event stream
   has one terminal event.

## Not Doing (Phase 0)

- No new conversation UX, citations, markdown, cost display, or attachments
  (Phase 2).
- No fallback/conformance/realtime/media governance (Phase 1).
- No new agent framework, second store, or public proxy.
- No production rollout; this plan ends at a green scenario and focused suites.

## Task → Contract Map

| Contract | Tasks |
|---|---|
| Context | 2, 3 |
| Durability | 1, 4, 5, 6 |
| Governance | 7, 8, 9, 10 |
| Surface | 11 |
| End-to-end harness | Checkpoint E (memory) and Checkpoint F (host release) |

## File Map

| File | Responsibility |
|------|----------------|
| `crates/contracts/forge-contracts/src/agent/run_state/mod.rs` | Add `system`, `history_len`, `run_deadline_unix`, `tool_calls_used`; constructors; queue/recover |
| `crates/runtime/forge-agent/src/driver.rs` | Cancellation contract, persisted limits, tool timeout, recovery transitions |
| `crates/runtime/forge-assistant/src/agent_store.rs` | Schema, memory store, trait: history, append_event, commit_terminal, resumable runs |
| `crates/runtime/forge-assistant/src/pg_agent_store.rs` | PostgreSQL implementations and transactions |
| `crates/runtime/forge-assistant/src/events.rs` | Event sink uses store-owned seq |
| `crates/runtime/forge-assistant/src/turn.rs` | `TurnInput`, history/system wiring, terminal commit, recovery resume |
| `crates/runtime/forge-assistant/src/history.rs` (new) | History trimming policy |
| `crates/runtime/forge-model/src/gateway.rs` | Invocation UUID, budget ceiling, prompt fail-closed |
| `crates/runtime/forge-model/src/route.rs`, `snapshot.rs` | `budget_policy_id` resolution/validation |
| `crates/modules/forge-module-assistant/src/{runtime,recovery,http/operator,http/customer}.rs` | Profile instructions, resume tick, HTTP input |
| `crates/modules/forge-module-ai/src/{schema,store,seed,admin_plane}.rs` | Budget SQL/seed/validation |
| `apps/forge-admin/server/src/assistant_host.rs` | Concurrent wake handling |
| `apps/forge-admin/web/src/modules/ops/assistant/{eventStream.ts,page.tsx}` | Spec-compliant stream and resume |
| `apps/forge-admin/web/src/modules/infra/ai/{types.ts,routes/page.tsx}` | `budget_policy_id` on routes UI |

---

## Task 1: Durable cancellation is edge-triggered

**Files:**
- Modify: `crates/runtime/forge-agent/src/driver.rs`
- Modify: `crates/runtime/forge-assistant/src/agent_store.rs`
- Modify: `crates/runtime/forge-assistant/src/pg_agent_store.rs`
- Test: `crates/runtime/forge-agent/tests/driver.rs`
- Test: `crates/modules/forge-module-assistant/tests/agent_store.rs`

**Interfaces:**
- Consumes: `RunControl::wait_cancelled`, `Cancellation`.
- Produces: no signature change; contract: `Ok(())` means cancelled, `Err` is
  transient.

- [x] **Step 1: Write the failing driver test**

Add a `FlakyOnceControl` that returns `Err` on the first poll and stays pending
afterwards, plus a `SlowModel` that sleeps 150 ms before `Completed`:

```rust
struct FlakyOnceControl { calls: AtomicUsize }
impl RunControl for FlakyOnceControl {
    fn wait_cancelled<'a>(&'a self, _: &'a str)
        -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>> {
        Box::pin(async move {
            if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(AgentContractError::Message("transient".into()));
            }
            std::future::pending::<()>().await;
            Ok(())
        })
    }
}
```

Drive a single-turn state with `FlakyOnceControl` and `SlowModel`; assert
`DriverOutcome::Finished` and `model.calls == 1`.

- [x] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-agent --test driver flaky_control_does_not_cancel`
Expected: FAIL with `Cancelled` / `ModelInterrupted`.

- [x] **Step 3: Implement the contract**

In `driver.rs`, inside `run_model_turn`, re-arm the future on `Err`:

```rust
let mut cancel_fut = control.wait_cancelled(&state.run_id);
loop {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => { /* existing interrupted path */ }
        res = &mut cancel_fut => match res {
            Ok(()) => { /* existing interrupted path */ }
            Err(err) => {
                tracing::warn!(error = %err, "cancel watchdog transient error; re-arming");
                cancel_fut = control.wait_cancelled(&state.run_id);
            }
        },
        next = model_stream.next() => { /* existing match */ }
    }
}
```

`wait_cancelled` already returns `Pin<Box<dyn Future>>`, so `cancel_fut` must
be `let mut` and must **not** be wrapped in `tokio::pin!` (a pinned stack
binding cannot be reassigned). Remove the existing `tokio::pin!` if present;
`Pin<Box<...>>` can be reassigned safely.

The test `ScriptedModel` has no `calls` field; add
`calls: AtomicUsize` and increment it in `complete`/`stream_complete`, then
assert `model.calls.load(Ordering::SeqCst) == 1`.

In `agent_store.rs` and `pg_agent_store.rs`, make `wait_cancel_requested` loop
without a terminal `Err`: keep the existing cadence (memory 5 ms, PG 20 ms),
remove the 50/100-iteration cap, and return `Ok(())` only when
`cancel_requested` is true.

- [x] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-agent --test driver`
`cargo test -p forge-module-assistant --test agent_store`
Expected: PASS, including a new `wait_cancel_requested_stays_pending_when_idle`
test that wraps the future in `tokio::time::timeout(100ms, ...)` and expects a
timeout, then cancels and expects `Ok(())`.

- [x] **Step 5: Commit (only if the user asked for commits)**

---

## Task 2: System prompt reaches every model call

**Files:**
- Modify: `crates/contracts/forge-contracts/src/agent/run_state/mod.rs`
- Modify: `crates/runtime/forge-assistant/src/turn.rs`
- Modify: `crates/modules/forge-module-assistant/src/http/operator.rs`
- Modify: `crates/modules/forge-module-assistant/src/http/customer.rs`
- Test: `crates/runtime/forge-agent/tests/run_state.rs`
- Test: `crates/runtime/forge-assistant/tests/turn.rs`

**Interfaces:**
- Produces: `AgentRunState.system: Option<String>`,
  `AgentRunState::with_history_and_system(run_id, conversation_id, input,
  history, system, tools)`, `TurnInput` in `turn.rs`.
- Produces: `accept_turn(input: TurnInput)` and `start_turn(input: TurnInput)`.

- [x] **Step 1: Write the failing contract test**

```rust
#[test]
fn system_prompt_is_queued_with_the_model_call() {
    let state = AgentRunState::with_history_and_system(
        "r1", "c1", "hello", Vec::new(), Some("SYSTEM".into()), Vec::new(),
    ).unwrap();
    assert_eq!(
        state.pending_model_call.as_ref().and_then(|r| r.system.as_deref()),
        Some("SYSTEM"),
    );
}
```

- [x] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-agent --test run_state system_prompt_is_queued`
Expected: FAIL — constructor does not exist.

- [x] **Step 3: Implement state + service plumbing**

1. Add fields to `AgentRunState`:

```rust
#[serde(default)]
pub system: Option<String>,
#[serde(default)]
pub history_len: usize,
```

2. `with_history` delegates to `with_history_and_system(..., None, ...)`.
   The new constructor records `history_len = history.len()` before appending
   the user message, stores `system`, then calls `queue_model_call()`.
3. `queue_model_call` sets `system: self.system.clone()`.
4. `AgentTransition::Recover` sets `system: next.system.clone()`.
5. Add `TurnInput` to `turn.rs` and change both entry points:

```rust
pub struct TurnInput {
    pub authority: AssistantAuthority,
    pub conversation_id: String,
    pub message: String,
    pub page_context: Option<AssistantPageContext>,
    pub system_prompt: String,
}
```

`accept_turn` builds the state with `with_history_and_system(...,
Some(input.system_prompt.clone()), schemas)`. Task 3 replaces the empty
`history` argument with the loaded history.
6. HTTP:
   - operator: `system_prompt: state.operator.profile.instructions.clone()`
   - customer: `system_prompt: customer.profile.instructions.clone()`
7. Update all test call sites with a helper:

```rust
fn input(authority: AssistantAuthority, conv: &str, msg: &str) -> TurnInput {
    TurnInput { authority, conversation_id: conv.into(), message: msg.into(),
                page_context: None, system_prompt: "test-system".into() }
}
```

- [x] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-agent --test run_state`
`cargo test -p forge-assistant --test turn`
`cargo test -p forge-module-assistant --test operator_http`
Expected: PASS; add `turn_model_request_carries_profile_instructions` using a
model that captures `request.system`.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 3: Conversation history is loaded and only new messages are persisted

**Files:**
- Create: `crates/runtime/forge-assistant/src/history.rs`
- Modify: `crates/runtime/forge-assistant/src/lib.rs`
- Modify: `crates/runtime/forge-assistant/src/agent_store.rs` (trait)
- Modify: `crates/runtime/forge-assistant/src/pg_agent_store.rs`
- Modify: `crates/runtime/forge-assistant/src/turn.rs`
- Test: `crates/runtime/forge-assistant/tests/turn.rs`
- Test: `crates/modules/forge-module-assistant/tests/agent_store.rs`

**Interfaces:**
- Produces: `HistoryPolicy { max_messages: usize, max_chars: usize }`,
  `build_history(messages: Vec<AssistantMessage>, policy) -> Vec<AgentMessage>`.
- Produces: `AssistantAgentStore::load_recent_messages(actor, scope,
  conversation_id, limit) -> Vec<AssistantMessage>`.

- [x] **Step 1: Write the failing turn test**

Use `ScriptedModel` that records each request. Run two turns on one
conversation; assert the second request's `messages` contains the first user
message and first assistant reply.

Add a second unit test `history_trimming_keeps_newest_within_budget`: 41
messages with one 33 000-character message; assert the result has at most 40
messages, total characters are at most 32 000, and the oversized message is
absent (dropped whole, not truncated).

- [x] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-assistant --test turn conversation_history_is_replayed`
Expected: FAIL — second request has one message.

- [x] **Step 3: Implement**

1. `history.rs`:

```rust
pub const DEFAULT_HISTORY: HistoryPolicy =
    HistoryPolicy { max_messages: 40, max_chars: 32_000 };

pub fn build_history(
    messages: Vec<AssistantMessage>,
    policy: HistoryPolicy,
) -> Vec<AgentMessage> {
    let mut out = Vec::new();
    let mut chars = 0usize;
    for message in messages.into_iter().rev().take(policy.max_messages) {
        let agent: AgentMessage = match serde_json::from_value(message.payload) {
            Ok(m) => m,
            Err(err) => { tracing::warn!(error = %err, "skip malformed history"); continue; }
        };
        let size = agent.content.chars().count();
        if chars + size > policy.max_chars { break; }
        chars += size;
        out.push(agent);
    }
    out.reverse();
    out
}
```

2. Store method:
   - memory: filter by actor/scope/conversation, sort by `message_seq`, keep the
     last `limit`.
   - PG: `ORDER BY message_seq DESC LIMIT $4`, then reverse in Rust.
3. In `accept_turn`, before building the state:

```rust
let prior = self.store
    .load_recent_messages(&authority.actor_user_id, &scope_key,
                          &input.conversation_id, DEFAULT_HISTORY.max_messages)
    .await?;
let history = build_history(prior, DEFAULT_HISTORY);
```

Pass `history` to `with_history_and_system`.
4. Update `finish_turn` in both stores now to append only
   `&state.messages[state.history_len..]`. Task 5 moves the same slice into
   `commit_terminal`; without this step a history-bearing run would duplicate
   its prior messages at terminal time.
5. Do not add any new `save_event` call site in this task; Task 4 removes the
   method.
6. `crates/runtime/forge-assistant/tests/turn.rs` has 15 `accept_turn`/
   `start_turn` call sites; replace every four-argument call with the `input`
   helper. Apply the `history_len` slice to both memory (`agent_store.rs`) and
   PG (`pg_agent_store.rs`) `finish_turn`; changing only one store duplicates
   history in the other backend.
7. `history_len` uses `#[serde(default)]`, so a pre-hardening run loads with
   `0`. That is correct: those runs never carried history, and all their
   messages are new. Do not reinterpret `0` as "unknown".

- [x] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-assistant --test turn`
`cargo test -p forge-module-assistant --test agent_store`
Expected: PASS, including `history_trimming_keeps_newest_within_budget`.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 4: Event sequence is allocated by the store

**Files:**
- Modify: `crates/runtime/forge-assistant/src/agent_store.rs`
- Modify: `crates/runtime/forge-assistant/src/pg_agent_store.rs`
- Modify: `crates/runtime/forge-assistant/src/events.rs`
- Modify: `crates/runtime/forge-assistant/src/turn.rs`
- Modify: `crates/modules/forge-module-assistant/src/migrations.rs`
- Modify: `crates/modules/forge-module-assistant/tests/migrations.rs` (fragment
  name list)
- Test: `crates/modules/forge-module-assistant/tests/agent_store.rs`
- Test: `crates/runtime/forge-assistant/tests/turn.rs`

**Interfaces:**
- Produces: `append_event(event: AssistantRunEvent) -> AssistantRunEvent`
  (input `seq` ignored).
- Produces: schema `assistant_run_seq(run_id PRIMARY KEY, next_seq BIGINT)`.
- Removes: `save_event(event, expected_seq)` from production call sites.

- [x] **Step 1: Write the failing store test**

```rust
#[tokio::test]
async fn append_event_allocates_contiguous_seq() {
    let store = MemoryAssistantAgentStore::new();
    // create thread/run first (existing helper in agent_store.rs tests)
    for expected in 2..=52u64 {
        let ev = ev_kind(AssistantRunEventKind::RunStarted);
        let saved = store.append_event(ev).await.unwrap();
        assert_eq!(saved.seq, expected);
    }
}
```

`ev_kind` does not exist; add a local fixture in the same test file:

```rust
fn ev_kind(kind: AssistantRunEventKind) -> AssistantRunEvent {
    AssistantRunEvent { run_id: "r1".into(), tenant: TenantScope::SingleTenant,
        scope_key: "s".into(), actor_user_id: "u1".into(),
        conversation_id: "c1".into(), seq: 0, kind, at_unix: 0 }
}
```

Also add a PG test (feature `postgres`) that runs two tasks appending 20 events
each and asserts 40 unique contiguous sequences.

- [x] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-module-assistant --test agent_store append_event_allocates`
Expected: FAIL — method missing.

- [x] **Step 3: Implement**

1. Add schema to `ASSISTANT_AGENT_SCHEMA_SQL` and a new fragment 7:

```sql
CREATE TABLE IF NOT EXISTS assistant_run_seq (
  run_id TEXT PRIMARY KEY,
  next_seq BIGINT NOT NULL
);
INSERT INTO assistant_run_seq (run_id, next_seq)
SELECT run_id, COALESCE(MAX(seq), 0) + 1
  FROM assistant_run_event GROUP BY run_id
ON CONFLICT (run_id) DO NOTHING;
```

2. Memory: `seqs: HashMap<String, u64>`; `append_event` takes
   `next = seqs.entry(run_id).or_insert(2)`. `create_run` must insert
   `seqs[run_id] = 2` in the same critical section that inserts the seq-1
   `RunStarted` event.
3. PG: one statement:

```sql
WITH bumped AS (
  INSERT INTO assistant_run_seq (run_id, next_seq) VALUES ($1, 2)
  ON CONFLICT (run_id) DO UPDATE
    SET next_seq = assistant_run_seq.next_seq + 1
  RETURNING next_seq - 1 AS seq
)
INSERT INTO assistant_run_event
  (run_id, tenant_id, scope_key, actor_user_id, conversation_id, seq, kind, payload)
SELECT $1,$2,$3,$4,$5,bumped.seq,$6,$7 FROM bumped
RETURNING seq
```

`$1..$7` are run_id, tenant_id, scope_key, actor_user_id, conversation_id,
kind, payload. `$1` appears twice but is bound once (positional parameters are
by number). `create_run` must insert
`assistant_run_seq(run_id, next_seq) VALUES ($1, 2)` in its transaction,
because it already wrote the seq-1 `RunStarted` event; otherwise the first
`append_event` returns 1 and hits the `(run_id, seq)` primary key.

4. `commit_transition_state`: inside its transaction, allocate each event via
   the same counter SQL (per kind, within the transaction), then insert. Remove
   the `SELECT COALESCE(MAX(seq), 0)` fallback entirely; it would race the
   counter and can emit duplicate or missing sequences.
5. `StoreEventSink::emit` calls `append_event`; remove the
   `events_after(0, 10_000)` scan.
6. Replace `save_event` usages in `turn.rs` and tests.

- [x] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-module-assistant --test agent_store`
`cargo test -p forge-assistant --test turn`
Expected: PASS; `append` is one round trip (assert via a counting wrapper if
the memory store exposes one).

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 5: Terminal commit is one idempotent transaction

**Files:**
- Modify: `crates/runtime/forge-assistant/src/agent_store.rs`
- Modify: `crates/runtime/forge-assistant/src/pg_agent_store.rs`
- Modify: `crates/runtime/forge-assistant/src/turn.rs`
- Test: `crates/modules/forge-module-assistant/tests/agent_store.rs`
- Test: `crates/runtime/forge-assistant/tests/turn.rs`

**Interfaces:**
- Produces: `commit_terminal(thread: &mut AssistantThread,
  state: &AgentRunState, kind: AssistantRunEventKind)
  -> Result<bool, AssistantStoreError>`; `Ok(false)` means a replayed no-op.
- Consumes: `append_event` sequence allocation (Task 4).

- [x] **Step 1: Write the failing idempotency test**

Create a run, drive it to `Done`, call `commit_terminal` twice. Assert message
count is unchanged after the second call, exactly one terminal event exists,
and the second call returns `Ok(false)`.
Add `outcome_unknown_commits_terminal`: a run ending `OutcomeUnknown` commits
`RunFailed { code: "outcome_unknown" }`, clears `active_run_id`, and is **not**
returned by `list_resumable_runs`; an explicit `Recover` then reopens it.

- [x] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-module-assistant --test agent_store terminal_commit_is_idempotent`
Expected: FAIL — method missing / duplicates.

- [x] **Step 3: Implement**

PG transaction:

```rust
// begin
// SELECT version, active_run_id FROM assistant_thread
//   WHERE scope_key=$1 AND actor_user_id=$2 AND audience=$3
//     AND conversation_id=$4 FOR UPDATE
// if active_run_id != Some(run_id) and terminal event exists -> commit, Ok(false)
// next_message_seq = SELECT COALESCE(MAX(message_seq),0)+1 ...
// for message in &state.messages[state.history_len..] { INSERT ... }
// UPDATE assistant_thread SET active_run_id=NULL, version=version+1,
//   summary=$5, updated_at=NOW()
// allocate seq via assistant_run_seq, INSERT terminal event
// commit
```

Memory implementation mirrors this under one mutex hold. `turn.rs` replaces
`finish_turn` + `save_event` with:

```rust
let _written = self
    .store
    .commit_terminal(&mut thread, &final_state, terminal_kind)
    .await?;
```

`commit_terminal` must also update the caller's `thread.version`,
`active_run_id`, and `summary`.
`OutcomeUnknown` is a terminal state too: commit `RunFailed {
code: "outcome_unknown" }`, clear `active_run_id`, and leave the separate
operator reconcile/recover action to reopen it. Automatic recovery must not
pick it up.
Delete the temporary `finish_turn` slicing added in Task 3; remove
`finish_turn` from the trait and both stores.

- [x] **Step 4: Run the focused tests**

  Run:
  `cargo test -p forge-module-assistant --test agent_store`
  `cargo test -p forge-assistant --test turn`
  `rg "finish_turn" crates/runtime/forge-assistant crates/modules/forge-module-assistant`
  Expected: no remaining trait/impl call site (a historical comment is fine).
  Expected: PASS; `terminal_commit_appends_only_new_messages` covers a run with
history.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 6: Orphaned runs are resumed; wake handling is concurrent

**Files:**
- Modify: `crates/runtime/forge-assistant/src/agent_store.rs` (trait)
- Modify: `crates/runtime/forge-assistant/src/pg_agent_store.rs`
- Modify: `crates/runtime/forge-assistant/src/turn.rs`
- Modify: `crates/modules/forge-module-assistant/src/recovery.rs`
- Modify: `crates/modules/forge-module-assistant/src/runtime.rs`
- Modify: `apps/forge-admin/server/src/assistant_host.rs`
- Test: `crates/runtime/forge-assistant/tests/turn.rs`

**Interfaces:**
- Produces: `list_resumable_runs(now_unix, stale_after_secs, limit) ->
  Vec<String>` for statuses `awaiting_model | awaiting_tools | running` with no
  live lease.
- Produces: `AssistantRuntimeSlot::recover_tick` resumes each id via
  `resume_run(run_id, "recovery:<pid>:<run_id>")`.

- [x] **Step 1: Write the failing recovery test**

Use a memory store and `AssistantTurnService`: accept a turn whose scripted
model returns one approval-required tool call; manually apply `Approve` via
`reduce` + `commit_transition_state` (no driver runs); then call
`recover_assistant_tick` and `resume_run`. Assert `Done` and the tool ran.

- [x] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-assistant --test turn orphaned_awaiting_tools_resumes`
Expected: FAIL — no resumable API / no drive.

- [x] **Step 3: Implement**

1. PG query:

```sql
SELECT r.run_id
  FROM forge_agent_runs r
  LEFT JOIN assistant_run_lease l ON l.run_id = r.run_id
 WHERE r.status IN ('awaiting_model','awaiting_tools','running')
   AND r.updated_at <= NOW() - ($2::bigint * INTERVAL '1 second')
   AND (l.run_id IS NULL OR l.expires_at <= NOW())
 ORDER BY r.updated_at ASC
 LIMIT $3
```

Memory store filters its runs/leases the same way.
2. `RecoveryReport` gains `resumable: Vec<String>`; `recover_assistant_tick`
   fills it.
3. `AssistantRuntimeSlot::recover_tick` calls the tick, then for each id calls
   `wake_run`; `wake_run` forwards the single owner string
   `recovery:<pid>:<run_id>` to `resume_run`. Do not use a second owner format,
   or the two callers will fight over the lease and always conflict.
4. `assistant_host.rs` wraps each `wake_run` in `tokio::spawn` guarded by
   `Arc<Semaphore>::new(4)` so one long run cannot block later notifications.

- [x] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-assistant --test turn`
`cargo test -p forge-module-assistant --test operator_http`
Expected: PASS; `resumable_query_excludes_terminal_and_live_lease`.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 7: Invocation IDs are globally unique

**Files:**
- Modify: `crates/runtime/forge-model/Cargo.toml`
- Modify: `crates/runtime/forge-model/src/gateway.rs`
- Test: `crates/runtime/forge-model/tests/prompt.rs`

**Interfaces:**
- Produces: `fn new_invocation_id() -> String` returning `inv_<uuidv4>`.

- [x] **Step 1: Write the failing test**

Build two gateways sharing one `Arc<MemoryInvocationSink>` and one control
plane; invoke once on each; assert both `start` calls succeeded and the sink
contains two distinct ids.

- [x] **Step 2: Run it and verify**

Run: `cargo test -p forge-model --test execute invocation_ids_are_unique`
Expected: FAIL with `AI_INVALID_REQUEST` duplicate id (two gateways both use
`inv_1`).

- [x] **Step 3: Implement**

Add `uuid = { workspace = true }` to `forge-model/Cargo.toml`; replace the
static counter and both `format!` sites with:

```rust
fn new_invocation_id() -> String { format!("inv_{}", uuid::Uuid::new_v4().simple()) }
```

- [x] **Step 4: Run the focused tests**

Run: `cargo test -p forge-model --test execute`
Run: `powershell -File scripts/check-dep-edges.ps1`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 8: Budget ceiling comes from the route policy

**Files:**
- Modify: `crates/runtime/forge-model/src/route.rs`
- Modify: `crates/runtime/forge-model/src/snapshot.rs`
- Modify: `crates/runtime/forge-model/src/gateway.rs`
- Modify: `crates/modules/forge-module-ai/src/schema.rs`
- Modify: `crates/modules/forge-module-ai/src/store.rs`
- Modify: `crates/modules/forge-module-ai/src/seed.rs`
- Modify: `crates/modules/forge-module-ai/src/admin_plane.rs` (validate the
  referenced policy like `admission`)
- Modify: `apps/forge-admin/server/tests/ai_e2e.rs`
- Modify: `apps/forge-admin/web/src/modules/infra/ai/types.ts` and
  `apps/forge-admin/web/src/modules/infra/ai/routes/page.tsx`
  (`budget_policy_id?: string | null`)
- Update every `RouteDefinition` literal: `crates/runtime/forge-model/tests/`
  `{streaming,route_resolution,execute,control_plane_snapshot}.rs`,
  `crates/modules/forge-module-ai/tests/{store,plane}.rs`,
  `apps/forge-admin/server/tests/ai_e2e.rs`, seed routes in
  `crates/modules/forge-module-ai/src/seed.rs`, and the row mapping in
  `crates/modules/forge-module-ai/src/store.rs` (count literals with
  `rg "RouteDefinition \\{"` before/after; the PG `SELECT`/`INSERT`/`UPDATE`
  column lists are separate from the Rust field)
- Test: `crates/runtime/forge-model/tests/execute.rs`
- Test: `crates/modules/forge-module-ai/tests/plane.rs`

**Interfaces:**
- Produces: `RouteDefinition.budget_policy_id: Option<String>`,
  `ResolvedRoute.budget_policy_id`, and `ResolvedRoute.route_key: RouteKey`.
- Produces: gateway `budget_ceiling(resolved, tenant) -> Result<u64, AiError>`.
- Changes: `BudgetRequest.budget_micros` is the policy ceiling, never
  `reserve * 1000`.

- [x] **Step 1: Write the failing tests**

1. Route without `budget_policy_id` and a tenant-scoped call: expect
   `AI_BUDGET_EXCEEDED` before the adapter is called (use a panicking adapter).
2. Route bound to a policy with `budget_micros = 0`: expect
   `AI_BUDGET_EXCEEDED`.
3. Route bound to a 10M policy: expect completion.

- [x] **Step 2: Run them and verify**

Run: `cargo test -p forge-model --test execute budget_policy`
Expected: FAIL — no field / calls pass with the wide ceiling.

- [x] **Step 3: Implement**

1. Add the fields with `#[serde(default)]`; copy the id in
   `RouteResolver::resolve`.
2. Persist it: add `budget_policy_id TEXT` to `SCHEMA_SQL` and append AI
   migration fragment 2
   (`ALTER TABLE forge_ai_route ADD COLUMN IF NOT EXISTS budget_policy_id TEXT`),
   then extend the `INSERT`, `UPDATE`, `SELECT`, and row mapping in
   `crates/modules/forge-module-ai/src/store.rs`.
3. `validate_candidate` rejects a binding whose policy is missing or whose
   `tenant_id`/`route` conflicts with the route; add
   `SnapshotError::UnknownBudgetPolicy(String)`. `AdminPlane::upsert_route`
   performs the same reference check so an HTTP write cannot persist a dangling
   id.
4. Gateway:

```rust
fn budget_ceiling(&self, resolved: &ResolvedRoute, tenant: Option<&str>)
    -> Result<u64, AiError> {
    let id = resolved.budget_policy_id.as_deref().ok_or_else(|| AiError::new(
        error_codes::AI_BUDGET_EXCEEDED, "route has no budget policy"))?;
    let policy = self.snapshot().budget_policies.by_id.get(id)
        .ok_or_else(|| AiError::new(error_codes::AI_BUDGET_EXCEEDED,
            format!("budget policy `{id}` missing")))?;
    if policy.tenant_id.as_deref().is_some_and(|t| Some(t) != tenant)
        || policy.route.as_deref().is_some_and(|r| r != resolved.route_key.as_str()) {
        return Err(AiError::new(error_codes::AI_BUDGET_EXCEEDED, "policy scope mismatch"));
    }
    Ok(policy.budget_micros)
}
```

Use it in `reserve_tenant_budget`; delete `reserve.saturating_mul(1_000)`.
5. PG ledger: remove `GREATEST(budget_micros, $3)`; use the stored ceiling in
   the `WHERE spent + reserved + $2 <= budget_micros` condition. On first
   insert use the policy ceiling:

```sql
INSERT INTO forge_ai_budget_window
  (tenant_id, budget_micros, updated_at_unix_ms)
VALUES ($1, $3, $4)
ON CONFLICT (tenant_id) DO NOTHING;

UPDATE forge_ai_budget_window
   SET reserved_micros = reserved_micros + $2,
       updated_at_unix_ms = $4
 WHERE tenant_id = $1
   AND spent_micros + reserved_micros + $2 <= budget_micros
RETURNING tenant_id;
```

An existing window keeps its provisioned ceiling (documented in the spec); an
admin reset is the only way to change it in Phase 0.
6. Seed both routes with `budget_policy_id: Some("tenant_default".into())`.
7. Update every `RouteDefinition` literal with `budget_policy_id`.

- [x] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-model --test execute --test route_resolution --test control_plane_snapshot`
`cargo test -p forge-module-ai --test plane --test bootstrap_seed`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 9: Limits are persisted and enforced; tools have a timeout

**Files:**
- Modify: `crates/contracts/forge-contracts/src/agent/run_state/mod.rs`
- Modify: `crates/runtime/forge-agent/src/driver.rs`
- Modify: `crates/runtime/forge-assistant/src/turn.rs`
- Test: `crates/runtime/forge-agent/tests/driver.rs`
- Test: `crates/runtime/forge-agent/tests/run_state.rs`

**Interfaces:**
- Produces: `AgentRunState.run_deadline_unix: Option<u64>`,
  `AgentRunState.tool_calls_used: u32`.
- Produces: `DriverLimits::default().run_timeout = Some(30 min)`.
- Consumes: `state.turn` as the persisted model-turn count.

- [x] **Step 1: Write the failing tests**

1. A tool handler that sleeps 1 s with `tool_timeout = 50 ms` must produce
   `ToolUnknown("TOOL_TIMEOUT")` and the run must not hang.
2. A state with `tool_calls_used = 32`, `max_tool_calls = 32` must not execute
   the tool and must persist `Cancelled`/`Failed`.
3. A state with `run_deadline_unix = now - 1` must terminate before the model
   call as `Cancelled` (terminal event `RunCancelled` with reason `run_timeout`).

Names: `tool_timeout_marks_unknown`, `persisted_tool_call_limit`,
`run_deadline_cancels_before_model`.

- [x] **Step 2: Run them and verify they fail**

Run: `cargo test -p forge-agent --test driver tool_timeout_marks_unknown`
Then: `cargo test -p forge-agent --test driver persisted_tool_call_limit`
Then: `cargo test -p forge-agent --test driver run_deadline_cancels_before_model`
Expected: FAIL — fields/behavior missing.

- [x] **Step 3: Implement**

1. Add the fields only; keep the `with_history_and_system` signature from
   Task 2. `accept_turn` constructs the state, then sets
   `state.run_deadline_unix = now_unix() + limit_secs` before persisting.
2. `apply_tool_results` increments `tool_calls_used` once per result (both
   `apply_one_tool_result` and batch callers go through it).
3. Driver:
   - before a model turn: `if state.turn >= self.limits.max_model_turns`
     apply `Cancel { reason: "max_model_turns" }` then return
     `DriverOutcome::Cancelled`;
   - before a tool effect: `if state.tool_calls_used >= max_tool_calls` apply
     `Cancel { reason: "max_tool_calls" }` then return
     `DriverOutcome::Cancelled`;
   - at the top of the loop: deadline check -> `Cancel { reason:
     "run_timeout" }` + `DriverOutcome::Cancelled`. Do **not** return
     `Failed`: there is no `Fail` transition, and `turn.rs` maps `Failed` to
     `RunFailed`, which would contradict the persisted `Cancelled` status.
   - tool execution:

```rust
let outcome = tokio::select! {
    biased;
    _ = cancel.cancelled() => ToolOutcome::Cancelled,
    _ = wait_cancelled_ok(control, &state.run_id) => ToolOutcome::Cancelled,
    res = tokio::time::timeout(self.limits.tool_timeout, invoke) => match res {
        Ok(Ok(value)) => ToolOutcome::Ok(value),
        Ok(Err(err)) => ToolOutcome::Err(err),
        Err(_) => ToolOutcome::Timeout,
    },
};
```

Define `wait_cancelled_ok(control, run_id)` in `driver.rs` as a loop over
`control.wait_cancelled(run_id)`: return on `Ok(())`, log and retry on `Err`.
Map `Timeout`/`Cancelled` to `ToolUnknown`; the reducer continues the run.

`run_tool_effect` currently takes `_control`; rename it to `control` and use
it in the select. Define a private enum in `driver.rs`:

```rust
enum ToolOutcome {
    Ok(serde_json::Value),
    Err(forge_contracts::agent::AgentContractError),
    Timeout,
    Cancelled,
}
```

The driver must read the persisted `state.tool_calls_used` for the limit, not
the local `tool_calls` variable, so a restarted driver cannot reset the count.
4. `accept_turn` sets `run_deadline_unix =
   now_unix() + limits.run_timeout.unwrap_or(30 min).as_secs()`.

- [x] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-agent --test driver`
`cargo test -p forge-agent --test run_state`
`cargo test -p forge-assistant --test turn`
Expected: PASS; existing `max_tool_calls_fails_closed` now asserts persisted
status.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 10: Prompt bindings fail closed until the pipeline exists

**Supersedes:** §5.4 of
`docs/superpowers/specs/2026-12-09-unified-ai-model-gateway-design.md` and the
prompt-injection wording in `docs/ops/AI-MODEL-GATEWAY.md` for Phase 0.

**Files:**
- Modify: `crates/runtime/forge-model/src/gateway.rs`
- Test: `crates/runtime/forge-model/tests/execute.rs`
- Modify: `docs/ops/AI-MODEL-GATEWAY.md`

**Interfaces:**
- Produces: `compile_prompt_snapshot(...) -> Result<PromptSnapshot, AiError>`;
  a binding that cannot be applied returns
  `AI_PROMPT_VALIDATION_FAILED` before admission/provider I/O.
- Removes: `let _ = request;` and the empty-variable `if let Ok` fallback.

- [x] **Step 1: Write the failing test**

Bind a route to an existing prompt key, invoke, and expect
`AI_PROMPT_VALIDATION_FAILED` with no invocation start and no adapter call.
Fixture: `candidate.prompts.by_key.insert("p1", PromptRecord { key: "p1",
active_version: Some("v1".into()) })`, `route.prompt_binding =
Some(prompt_binding("p1", "v1"))`, and assert
`sink.starts().is_empty()` after the error.

- [x] **Step 2: Run it and verify**

Run: `cargo test -p forge-model --test prompt prompt_binding_fails_closed`
Expected: FAIL — invocation succeeds and records a prompt key.

- [x] **Step 3: Implement**

```rust
fn compile_prompt_snapshot(&self, resolved: &ResolvedRoute, _request: &ModelRequest)
    -> Result<PromptSnapshot, AiError> {
    if resolved.prompt_binding.is_none() {
        return Ok(PromptSnapshot { key: None, version: None, content_hash: None });
    }
    let binding = resolved.prompt_binding.as_ref().expect("checked above");
    Err(AiError::new(
        error_codes::AI_PROMPT_VALIDATION_FAILED,
        format!("prompt `{}` binding cannot be applied by this build",
                binding.prompt_key),
    ))
}
```

Update `docs/ops/AI-MODEL-GATEWAY.md` to state that Phase 0 rejects prompt
bindings and Phase 1 adds injection.

- [x] **Step 4: Run the focused tests**

Run: `cargo test -p forge-model --test execute --test prompt`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 11: Frontend stream resumes and parses correctly

**Files:**
- Modify: `apps/forge-admin/web/src/modules/ops/assistant/eventStream.ts`
- Modify: `apps/forge-admin/web/src/modules/ops/assistant/page.tsx`
- Test: `apps/forge-admin/web/tests/admin/assistant-event-stream.test.ts`
- Test: `apps/forge-admin/web/tests/pages/assistant-runtime.test.tsx`

**Interfaces:**
- Produces: `parseSseFrame`/line parser handling `\r\n`, multi-line `data:`,
  `id:`, `retry:`, comments; `EventStreamState.lastSeq` is the resume point.
- Produces: `followRun(runId, after?)`; `send` passes `0`, approval/cancel
  re-follow passes `lastSeqRef.current`, and `onEvent` advances the ref.

- [x] **Step 1: Write the failing tests**

1. A CRLF frame with `id: 7`, two `data:` lines parses to one `assistant`
   event with `lastSeq = 7`.
2. `followRun(runId, lastSeq)` (the approval path) starts at `lastSeq` and does
   not duplicate text; a fresh run still starts at 0.
3. An approval payload without `tool_call_key` disables approval instead of
   posting `"tool"`.

- [x] **Step 2: Run them and verify they fail**

Run: `pnpm -C apps/forge-admin/web test -- assistant`
Expected: FAIL.

- [x] **Step 3: Implement**

1. Rewrite the SSE loop in `eventStream.ts`:

```ts
// normalize \r\n, split on blank lines, track id/event/data[],
// join data with "\n", ignore ":" comments, retain retry.
```

2. `followAssistantEvents` starts from `opts.after ?? 0`; on SSE failure the
   JSON fallback continues from `state.lastSeq`, not 0.
3. `page.tsx` (ops assistant page):

```ts
const lastSeqRef = useRef(0);
const followRun = useCallback(async (runId: string, after = 0) => {
  const result = await followAssistantEvents({
    runId,
    after,
    onEvent: (ev) => {
      lastSeqRef.current = Math.max(lastSeqRef.current, ev.seq);
      // existing delta/approval handling
    },
  });
  lastSeqRef.current = Math.max(lastSeqRef.current, result.lastSeq);
  ...
}, []);
```

Call sites: `send` uses `followRun(accept.run_id, 0)`; approval confirm uses
`followRun(current.runId, lastSeqRef.current)`; cancel uses the same resume
form. Match the existing handler names in `page.tsx` (do not invent
`AssistantPage` / `confirmPending` identifiers).

4. `toolKeyFromPayload` returns `""`; when empty, show an error and refresh
   history; `onCancel` rejection keeps the panel open and shows the error.

- [x] **Step 4: Run the focused tests**

Run: `pnpm -C apps/forge-admin/web test -- assistant`
Run: `pnpm -C apps/forge-admin/web typecheck`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Checkpoints

- [x] **Checkpoint A (after Task 3):**
  `cargo test -p forge-contracts -p forge-assistant -p forge-agent`
  `powershell -File scripts/check-standards.ps1`
  Review: system prompt + history appear in the model request; `finish_turn`
  slices from `history_len` (temporary; Task 5 moves it into
  `commit_terminal`).
- [x] **Checkpoint B (after Task 6):**
  `cargo test -p forge-assistant --test turn`
  `cargo test -p forge-module-assistant --test agent_store`
  and a manual kill/restart rehearsal. Review: no duplicate events, no duplicate
  messages, orphan resumes.
- [x] **Checkpoint C (after Task 9):**
  `cargo test -p forge-model -p forge-agent -p forge-assistant`
  `powershell -File scripts/check-dep-edges.ps1`
  Review: budget/limits fail closed, tool timeout is `unknown`.
- [x] **Checkpoint D (after Task 11):**
  `pnpm -C apps/forge-admin/web test && pnpm -C apps/forge-admin/web typecheck`
  `powershell -File scripts/check-standards.ps1`
  `powershell -File scripts/check-dep-edges.ps1`
- [x] **Checkpoint E (walking skeleton, memory):**
  Add `crates/runtime/forge-assistant/tests/e2e_turn.rs` using the memory store
  and a scripted model. Run the Definition of Done scenario: system + history,
  two deltas, approval, reconnect from `lastSeq`, drop the worker, construct a
  new `AssistantTurnService` over the same store, resume, and assert one
  terminal event and no duplicate messages. This is the memory smoke test; it
  is **not** the release gate.
- [ ] **Checkpoint F (host release gate, PG + process + SSE):**
  Add `apps/forge-admin/server/tests/assistant_checkpoint_f.rs` (not
  `assistant_runtime.rs`, which is OpenAPI/fixture smoke). Soft-skip without
  `FORGE_DATABASE_URL` + `module-assistant`. When live: start the host against
  PostgreSQL, send a turn over HTTP, read SSE until two deltas, pause for
  approval, reconnect with `?after=<lastSeq>` (and `Last-Event-ID`), kill the
  worker/host process, start a new process, resume the run, and assert one
  terminal event and no duplicate messages. Vitest covers the browser parser
  against the same frames. This is the Phase 0 release gate.

## Deferred to Phase 1

| Spec item | Reason |
|-----------|--------|
| Retry/fallback `RetryClass` matrix | Separate gateway plan; needs provider error fixtures |
| Conformance gating for routing/realtime/media | Requires seed/admin changes and conformance fixtures |
| Approval TOCTOU revalidation + guardrails | Larger contract change; Phase 1 plan |
| KB tenant/UTF-8/citations | Phase 1 plan |
| Admin tenant scoping / MCP schema / live provider I/O probe | Phase 1+ (ETag + honest connection test landed; live I/O still skipped) |
| Retention jobs/backup tombstone replay/eval CI | Phase 1/ops plan |
| Turn idempotency (`client_turn_id`) | Phase 1 plan |

## Phase 1 Plan B — Governed Capabilities (outline)

**Entry:** Phase 0 end-to-end scenario green; no open P0. **Exit:** every
assistant action is policy-checked and every provider class has a defined
fallback.

- Governance: one `RetryClass` table for invoke/stream; 5xx/network fallback;
  401 rotate, 403 terminal, quota cooldown; request-timeout semantics.
- Routing: conformance gating; realtime/media either fully governed or
  explicitly unsupported; param overrides applied.
- Approval: revalidate schema/policy/arguments/principal at execution; stale
  approvals become one tool result; approval TTL sweeper.
- Guardrails: untrusted envelope for KB/MCP/tool output; output schema
  validation; no silent substring matching.
- Knowledge: tenant column, char-safe snippets, citation structure, locale FTS,
  retrieval budget, index freshness.
- Security: egress at control-plane write + resolved-IP check; secret delete;
  MCP schema/projection alignment; tenant filters on Admin AI.
- Ops: retention scheduler, tombstone replay on restore, eval CI gate.

## Phase 2 Plan C — Product Surface (outline)

**Entry:** Phase 1 policy gates green. **Exit:** an operator can complete a real
task and understand what happened.

- Conversation list/rename/delete/search; active-run indicator.
- Message actions: stop, regenerate, copy, edit-and-resend.
- Citations panel, tool activity timeline, cost/TTFT/route/prompt version.
- Approval states (pending/approved/denied/expired/stale) and an actionable
  error surface.
- Sanitized markdown, empty/loading/streaming/reconnecting/offline states.
- Feedback → eval fixture; operator dashboard for runs/approvals/usage.

## Phase 3 Plan D — Operational Excellence (outline)

**Entry:** D1/D2 after P0; D3–D6 after Phase 2 and B10. **Exit:** release gate is evidence-based.

- SLO dashboards for TTFT, success, wake latency, recovery, append latency,
  duplicate terminals, cost attribution.
- Load/chaos: provider outage, PG failover, worker kill, approval storm.
- Recovery drills and backup/restore with tombstones.
- Conformance/eval CI and doc drift gates.
- Upgrade rehearsal for run-state format and migrations.

## Self-Review

- **Spec coverage:** Tasks 1–9 close F1–F9; Task 11 closes F12; Task 10 makes
  F4 truthful (Task 2 closes F2). F10/F11 are explicitly deferred and marked in
  the spec.
- **Placeholder scan:** No `TODO`/`TBD` steps; every task names files,
  signatures, tests, and commands.
- **Type consistency:** `system: Option<String>`, `history_len: usize`,
  `run_deadline_unix: Option<u64>`, `tool_calls_used: u32`,
  `append_event(AssistantRunEvent) -> AssistantRunEvent`,
  `commit_terminal(&mut AssistantThread, &AgentRunState,
  AssistantRunEventKind) -> Result<bool, AssistantStoreError>`,
  `list_resumable_runs(u64, u64, usize) -> Vec<String>`.
- **Scope check:** Phase 0 is one shippable assistant-correctness slice; the
  gateway/security/KB items are split into Phase 1 plans rather than one
  unreviewable branch.

## Review Dispositions (2026-12-10)

- **Fixed from the independent reviews:** `run_state` test target moved to
  `forge-agent`; `cancel_fut` uses `Pin<Box<...>>` without `tokio::pin!`;
  `run_tool_effect` takes `control` and defines `ToolOutcome`; `create_run`
  initializes `assistant_run_seq` at 2; the CTE's repeated `$1` is documented as
  one binding; `commit_terminal` returns `Result<bool, _>`; deadline/limits
  return `Cancelled` rather than `Failed`; budget uses `self.snapshot()`;
  `RouteDefinition` literals plus AI schema/store/admin/frontend are listed;
  `commit_transition_state` drops the `MAX(seq)` fallback; the resumable SQL
  uses `$2::bigint * INTERVAL '1 second'`; recovery uses one owner string; the
  frontend advances `lastSeqRef` inside `onEvent` and treats first-vs-resume
  explicitly; Checkpoint A's `finish_turn` wording and dep-edge gates are
  corrected.

## Review Dispositions (2026-12-11, pre-execution)

- **Fixed path drift:** frontend lives under
  `apps/forge-admin/web/src/modules/ops/assistant/` (`eventStream.ts`,
  `page.tsx`), not `src/admin/modules/assistant/AssistantPage.tsx`. AI Admin
  UI lives under `src/modules/infra/ai/` (`types.ts`, `routes/page.tsx`), not
  `src/admin/modules/ai/RoutesPage.tsx`.
- **Fixed architecture wording:** there is no Task 0; Checkpoint E is the
  walking skeleton written at the end and left unignored.
- **Fixed migration ids:** assistant fragment 7 / AI fragment 2 confirmed
  against `migrations.rs` / `schema.rs`.
- **Locked Phase 0 open questions** into Global Constraints (30 min timeout,
  40/32k history, platform-wide AI Admin, Cargo-feature wording).
- **Execution mode:** inline `executing-plans` only (user: no subagents).
- **Workspace:** master has unrelated payment hardening WIP; execute in an
  isolated worktree/branch from `origin/master`.
- **Rejected with evidence:** `crates/modules/forge-module-assistant/tests/
  agent_store.rs` exists (module test target is valid); Task 2 closes F2, not
  F4 — Task 10 is the F4 task; no plan path uses
  `crates/runtime/forge-module-ai`.
- **Still unverified until implementation:** live-PostgreSQL CTE parameter
  binding, migration backfill, and the `Pin<Box>` re-arm under the borrow
  checker. First step for Tasks 1/4/6 remains the failing test (+ PG where
  featured).
