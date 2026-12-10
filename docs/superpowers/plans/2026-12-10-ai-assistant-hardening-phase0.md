# AI Assistant Hardening Phase 0 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` (if available) or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Remove the nine production blockers in the assistant path so a turn
keeps its system prompt and history, survives provider latency and restarts,
allocates durable event sequences, resumes orphaned runs, and enforces budget
and time limits.

**Architecture:** Keep the existing `AgentRunState` + pure `reduce` +
lease/outbox design. Add additive state fields, one store-owned event sequence,
one terminal transaction, and recovery-driven resume. No new runtime, no second
state store, no dual-read.

**Tech Stack:** Rust 2021, Axum, SQLx/PostgreSQL, React 19 + TanStack Query +
Vitest.

**Spec:** `docs/superpowers/specs/2026-12-10-ai-assistant-hardening-design.md`

## Global Constraints

- One state machine: `forge_contracts::agent::AgentRunState`; no assistant-run
  status enum.
- Run-state changes are additive `#[serde(default)]` fields; `AGENT_RUN_FORMAT`
  stays 2 and old JSON must deserialize.
- Migrations are append-only fragments; never renumber existing fragments.
- No silent fallback: missing budget policy, unapplied prompt, unknown
  conformance, and tenant mismatch fail with a stable code.
- Tenant comes from `Identity`/`AssistantAuthority`, never from model args.
- Every behavior change starts with a failing test; run the focused crate test
  before moving on.
- Do not commit unless the user explicitly asks.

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
| `crates/modules/forge-module-ai/src/{store,seed}.rs` | Budget SQL/seed |
| `apps/forge-admin/server/src/assistant_host.rs` | Concurrent wake handling |
| `apps/forge-admin/web/src/admin/modules/assistant/{eventStream.ts,AssistantPage.tsx}` | Spec-compliant stream and resume |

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

- [ ] **Step 1: Write the failing driver test**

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

- [ ] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-agent --test driver flaky_control_does_not_cancel`
Expected: FAIL with `Cancelled` / `ModelInterrupted`.

- [ ] **Step 3: Implement the contract**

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

In `agent_store.rs` and `pg_agent_store.rs`, make `wait_cancel_requested` loop
without a terminal `Err`: poll every 25 ms (memory) / 250 ms (PG), return
`Ok(())` only when `cancel_requested` is true.

- [ ] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-agent --test driver`
`cargo test -p forge-module-assistant --test agent_store`
Expected: PASS, including a new `wait_cancel_requested_stays_pending_when_idle`
test that wraps the future in `tokio::time::timeout(100ms, ...)` and expects a
timeout, then cancels and expects `Ok(())`.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 2: System prompt reaches every model call

**Files:**
- Modify: `crates/contracts/forge-contracts/src/agent/run_state/mod.rs`
- Modify: `crates/runtime/forge-assistant/src/turn.rs`
- Modify: `crates/modules/forge-module-assistant/src/http/operator.rs`
- Modify: `crates/modules/forge-module-assistant/src/http/customer.rs`
- Test: `crates/contracts/forge-contracts/tests/run_state.rs`
- Test: `crates/runtime/forge-assistant/tests/turn.rs`

**Interfaces:**
- Produces: `AgentRunState.system: Option<String>`,
  `AgentRunState::with_history_and_system(run_id, conversation_id, input,
  history, system, tools)`, `TurnInput` in `turn.rs`.
- Produces: `accept_turn(input: TurnInput)` and `start_turn(input: TurnInput)`.

- [ ] **Step 1: Write the failing contract test**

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

- [ ] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-contracts --test run_state system_prompt_is_queued`
Expected: FAIL — constructor does not exist.

- [ ] **Step 3: Implement state + service plumbing**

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

- [ ] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-contracts --test run_state`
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

- [ ] **Step 1: Write the failing turn test**

Use `ScriptedModel` that records each request. Run two turns on one
conversation; assert the second request's `messages` contains the first user
message and first assistant reply.

- [ ] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-assistant --test turn conversation_history_is_replayed`
Expected: FAIL — second request has one message.

- [ ] **Step 3: Implement**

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

- [ ] **Step 4: Run the focused tests**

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
- Test: `crates/modules/forge-module-assistant/tests/agent_store.rs`
- Test: `crates/runtime/forge-assistant/tests/turn.rs`

**Interfaces:**
- Produces: `append_event(event: AssistantRunEvent) -> AssistantRunEvent`
  (input `seq` ignored).
- Produces: schema `assistant_run_seq(run_id PRIMARY KEY, next_seq BIGINT)`.
- Removes: `save_event(event, expected_seq)` from production call sites.

- [ ] **Step 1: Write the failing store test**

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

Also add a PG test (feature `postgres`) that runs two tasks appending 20 events
each and asserts 40 unique contiguous sequences.

- [ ] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-module-assistant --test agent_store append_event_allocates`
Expected: FAIL — method missing.

- [ ] **Step 3: Implement**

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
   `next = seqs.entry(run_id).or_insert(2)` (create_run initializes to 2 after
   seq 1), inserts, increments.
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

4. `commit_transition_state`: inside its transaction, allocate each event via
   the same counter SQL, then insert. Do not use `MAX(seq)`.
5. `StoreEventSink::emit` calls `append_event`; remove the
   `events_after(0, 10_000)` scan.
6. Replace `save_event` usages in `turn.rs` and tests.

- [ ] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-module-assistant --test agent_store`
`cargo test -p forge-assistant --test turn`
`cargo test -p forge-module-assistant --test agent_store`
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
  state: &AgentRunState, kind: AssistantRunEventKind) -> ()`.
- Consumes: `append_event` sequence allocation (Task 4).

- [ ] **Step 1: Write the failing idempotency test**

Create a run, drive it to `Done`, call `commit_terminal` twice. Assert message
count is unchanged after the second call and exactly one terminal event exists.

- [ ] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-module-assistant --test agent_store terminal_commit_is_idempotent`
Expected: FAIL — method missing / duplicates.

- [ ] **Step 3: Implement**

PG transaction:

```rust
// begin
// SELECT version, active_run_id FROM assistant_thread
//   WHERE scope_key=$1 AND actor_user_id=$2 AND audience=$3
//     AND conversation_id=$4 FOR UPDATE
// if active_run_id != Some(run_id) and terminal event exists -> commit, Ok(())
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
if !matches!(outcome, DriverOutcome::OutcomeUnknown { .. }) {
    self.store.commit_terminal(&mut thread, &final_state, terminal_kind).await?;
}
```

`commit_terminal` must also update the caller's `thread.version`,
`active_run_id`, and `summary`.

- [ ] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-module-assistant --test agent_store`
`cargo test -p forge-assistant --test turn`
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
  `resume_run(run_id, "recovery:<pid>")`.

- [ ] **Step 1: Write the failing recovery test**

Use a memory store and `AssistantTurnService`: accept a turn whose scripted
model returns one approval-required tool call; manually apply `Approve` via
`reduce` + `commit_transition_state` (no driver runs); then call
`recover_assistant_tick` and `resume_run`. Assert `Done` and the tool ran.

- [ ] **Step 2: Run it and verify it fails**

Run: `cargo test -p forge-assistant --test turn orphaned_awaiting_tools_resumes`
Expected: FAIL — no resumable API / no drive.

- [ ] **Step 3: Implement**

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
   `wake_run` with `recovery:<pid>:<run_id>`; log failures at warn.
4. `assistant_host.rs` wraps each `wake_run` in `tokio::spawn` guarded by
   `Arc<Semaphore>::new(4)` so one long run cannot block later notifications.

- [ ] **Step 4: Run the focused tests**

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
- Test: `crates/runtime/forge-model/tests/execute.rs`

**Interfaces:**
- Produces: `fn new_invocation_id() -> String` returning `inv_<uuidv4>`.

- [ ] **Step 1: Write the failing test**

Build two gateways sharing one `Arc<MemoryInvocationSink>` and one control
plane; invoke once on each; assert both `start` calls succeeded and the sink
contains two distinct ids.

- [ ] **Step 2: Run it and verify**

Run: `cargo test -p forge-model --test execute invocation_ids_are_unique`
Expected: FAIL with `AI_INVALID_REQUEST` duplicate id (two gateways both use
`inv_1`).

- [ ] **Step 3: Implement**

Add `uuid = { workspace = true }` to `forge-model/Cargo.toml`; replace the
static counter and both `format!` sites with:

```rust
fn new_invocation_id() -> String { format!("inv_{}", uuid::Uuid::new_v4().simple()) }
```

- [ ] **Step 4: Run the focused tests**

Run: `cargo test -p forge-model --test execute`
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
- Update every `RouteDefinition` literal: `crates/runtime/forge-model/tests/`
  `{streaming,route_resolution,execute,control_plane_snapshot}.rs`,
  `crates/modules/forge-module-ai/tests/{store,plane}.rs`, and the row mapping
  in `crates/modules/forge-module-ai/src/store.rs`
- Test: `crates/runtime/forge-model/tests/execute.rs`
- Test: `crates/modules/forge-module-ai/tests/plane.rs`

**Interfaces:**
- Produces: `RouteDefinition.budget_policy_id: Option<String>`,
  `ResolvedRoute.budget_policy_id`, and `ResolvedRoute.route_key: RouteKey`.
- Produces: gateway `budget_ceiling(resolved, tenant) -> Result<u64, AiError>`.
- Changes: `BudgetRequest.budget_micros` is the policy ceiling, never
  `reserve * 1000`.

- [ ] **Step 1: Write the failing tests**

1. Route without `budget_policy_id` and a tenant-scoped call: expect
   `AI_BUDGET_EXCEEDED` before the adapter is called (use a panicking adapter).
2. Route bound to a policy with `budget_micros = 0`: expect
   `AI_BUDGET_EXCEEDED`.
3. Route bound to a 10M policy: expect completion.

- [ ] **Step 2: Run them and verify**

Run: `cargo test -p forge-model --test execute budget_policy`
Expected: FAIL — no field / calls pass with the wide ceiling.

- [ ] **Step 3: Implement**

1. Add the fields with `#[serde(default)]`; copy the id in
   `RouteResolver::resolve`.
2. Persist it: add `budget_policy_id TEXT` to `SCHEMA_SQL` and append AI
   migration fragment 2
   (`ALTER TABLE forge_ai_route ADD COLUMN IF NOT EXISTS budget_policy_id TEXT`),
   then extend the `INSERT`, `UPDATE`, `SELECT`, and row mapping in
   `crates/modules/forge-module-ai/src/store.rs`.
3. `validate_candidate` rejects a binding whose policy is missing or whose
   `tenant_id`/`route` conflicts with the route.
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
   insert use the policy ceiling.
6. Seed both routes with `budget_policy_id: Some("tenant_default".into())`.
7. Update every `RouteDefinition` literal with `budget_policy_id`.

- [ ] **Step 4: Run the focused tests**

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
- Test: `crates/contracts/forge-contracts/tests/run_state.rs`

**Interfaces:**
- Produces: `AgentRunState.run_deadline_unix: Option<u64>`,
  `AgentRunState.tool_calls_used: u32`.
- Produces: `DriverLimits::default().run_timeout = Some(30 min)`.
- Consumes: `state.turn` as the persisted model-turn count.

- [ ] **Step 1: Write the failing tests**

1. A tool handler that sleeps 1 s with `tool_timeout = 50 ms` must produce
   `ToolUnknown("TOOL_TIMEOUT")` and the run must not hang.
2. A state with `tool_calls_used = 32`, `max_tool_calls = 32` must not execute
   the tool and must persist `Cancelled`/`Failed`.
3. A state with `run_deadline_unix = now - 1` must terminate before the model
   call.

- [ ] **Step 2: Run them and verify they fail**

Run: `cargo test -p forge-agent --test driver limits`
Expected: FAIL — fields/behavior missing.

- [ ] **Step 3: Implement**

1. Add the fields only; keep the `with_history_and_system` signature from
   Task 2. `accept_turn` constructs the state, then sets
   `state.run_deadline_unix = now_unix() + limit_secs` before persisting.
2. `apply_tool_results` increments `tool_calls_used` once per result (both
   `apply_one_tool_result` and batch callers go through it).
3. Driver:
   - before a model turn: `if state.turn >= self.limits.max_model_turns`
     apply `Cancel` then return `Failed { code: "MAX_MODEL_TURNS" }`;
   - before a tool effect: `if state.tool_calls_used >= max_tool_calls` apply
     `Cancel` then return `Failed { code: "MAX_TOOL_CALLS" }`;
   - at the top of the loop: deadline check -> `Cancel` +
     `Failed { code: "RUN_TIMEOUT" }`;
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
4. `accept_turn` sets `run_deadline_unix =
   now_unix() + limits.run_timeout.unwrap_or(30 min).as_secs()`.

- [ ] **Step 4: Run the focused tests**

Run:
`cargo test -p forge-agent --test driver`
`cargo test -p forge-contracts --test run_state`
`cargo test -p forge-assistant --test turn`
Expected: PASS; existing `max_tool_calls_fails_closed` now asserts persisted
status.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 10: Prompt bindings fail closed until the pipeline exists

**Files:**
- Modify: `crates/runtime/forge-model/src/gateway.rs`
- Test: `crates/runtime/forge-model/tests/execute.rs`
- Modify: `docs/ops/AI-MODEL-GATEWAY.md`

**Interfaces:**
- Produces: `compile_prompt_snapshot(...) -> Result<PromptSnapshot, AiError>`;
  a binding that cannot be applied returns
  `AI_PROMPT_VALIDATION_FAILED` before admission/provider I/O.
- Removes: `let _ = request;` and the empty-variable `if let Ok` fallback.

- [ ] **Step 1: Write the failing test**

Bind a route to an existing prompt key, invoke, and expect
`AI_PROMPT_VALIDATION_FAILED` with no invocation start and no adapter call.

- [ ] **Step 2: Run it and verify**

Run: `cargo test -p forge-model --test execute prompt_binding_fails_closed`
Expected: FAIL — invocation succeeds and records a prompt key.

- [ ] **Step 3: Implement**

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

- [ ] **Step 4: Run the focused tests**

Run: `cargo test -p forge-model --test execute --test prompt`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task 11: Frontend stream resumes and parses correctly

**Files:**
- Modify: `apps/forge-admin/web/src/admin/modules/assistant/eventStream.ts`
- Modify: `apps/forge-admin/web/src/admin/modules/assistant/AssistantPage.tsx`
- Test: `apps/forge-admin/web/tests/admin/assistant-event-stream.test.ts`
- Test: `apps/forge-admin/web/tests/pages/assistant-runtime.test.tsx`

**Interfaces:**
- Produces: `parseSseFrame`/line parser handling `\r\n`, multi-line `data:`,
  `id:`, `retry:`, comments; `EventStreamState.lastSeq` is the resume point.
- Produces: `followRun(runId, after)` uses `lastSeqRef.current`; approval
  re-follow passes the current `lastSeq`.

- [ ] **Step 1: Write the failing tests**

1. A CRLF frame with `id: 7`, two `data:` lines parses to one `assistant`
   event with `lastSeq = 7`.
2. A second `followRun` starts at `lastSeq` and does not duplicate text.
3. An approval payload without `tool_call_key` disables approval instead of
   posting `"tool"`.

- [ ] **Step 2: Run them and verify they fail**

Run: `pnpm -C apps/forge-admin/web test -- assistant`
Expected: FAIL.

- [ ] **Step 3: Implement**

1. Rewrite the SSE loop in `eventStream.ts`:

```ts
// normalize \r\n, split on blank lines, track id/event/data[],
// join data with "\n", ignore ":" comments, retain retry.
```

2. `followAssistantEvents` starts from `opts.after ?? 0`; on SSE failure the
   JSON fallback continues from `state.lastSeq`, not 0.
3. `AssistantPage`:

```ts
const lastSeqRef = useRef(0);
const followRun = useCallback(async (runId: string) => {
  const result = await followAssistantEvents({ runId, after: lastSeqRef.current, ... });
  lastSeqRef.current = result.lastSeq;
  ...
}, []);
```

4. `toolKeyFromPayload` returns `""`; when empty, show an error and refresh
   history; `onCancel` rejection keeps the panel open and shows the error.

- [ ] **Step 4: Run the focused tests**

Run: `pnpm -C apps/forge-admin/web test -- assistant`
Run: `pnpm -C apps/forge-admin/web typecheck`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Checkpoints

- [ ] **Checkpoint A (after Task 3):**
  `cargo test -p forge-contracts -p forge-assistant -p forge-agent`
  Review: system prompt + history appear in the model request; terminal
  persistence not yet changed.
- [ ] **Checkpoint B (after Task 6):**
  `cargo test -p forge-assistant --test turn --test agent_store`
  and a manual kill/restart rehearsal. Review: no duplicate events, no duplicate
  messages, orphan resumes.
- [ ] **Checkpoint C (after Task 9):**
  `cargo test -p forge-model -p forge-agent -p forge-assistant`
  Review: budget/limits fail closed, tool timeout is `unknown`.
- [ ] **Checkpoint D (after Task 11):**
  `pnpm -C apps/forge-admin/web test && pnpm -C apps/forge-admin/web typecheck`
  `powershell -File scripts/check-standards.ps1`
  `powershell -File scripts/check-dep-edges.ps1`

## Deferred to Phase 1

| Spec item | Reason |
|-----------|--------|
| Retry/fallback `RetryClass` matrix | Separate gateway plan; needs provider error fixtures |
| Conformance gating for routing/realtime/media | Requires seed/admin changes and conformance fixtures |
| Approval TOCTOU revalidation + guardrails | Larger contract change; Phase 1 plan |
| KB tenant/UTF-8/citations | Phase 1 plan |
| Admin ETag/tenant scoping/MCP schema | Phase 1 plan |
| Retention jobs/backup tombstone replay/eval CI | Phase 1/ops plan |
| Turn idempotency (`client_turn_id`) | Phase 1 plan |

## Self-Review

- **Spec coverage:** Tasks 1–9 close F1–F9; Task 11 closes F12; Task 10 makes
  F4 truthful. F10/F11 are explicitly deferred and marked in the spec.
- **Placeholder scan:** No `TODO`/`TBD` steps; every task names files,
  signatures, tests, and commands.
- **Type consistency:** `system: Option<String>`, `history_len: usize`,
  `run_deadline_unix: Option<u64>`, `tool_calls_used: u32`,
  `append_event(AssistantRunEvent) -> AssistantRunEvent`,
  `commit_terminal(&mut AssistantThread, &AgentRunState,
  AssistantRunEventKind)`,
  `list_resumable_runs(u64, u64, usize) -> Vec<String>`.
- **Scope check:** Phase 0 is one shippable assistant-correctness slice; the
  gateway/security/KB items are split into Phase 1 plans rather than one
  unreviewable branch.
