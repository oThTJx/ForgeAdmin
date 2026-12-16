> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge AI Assistant Hardening Design

**Status:** Approved for Phase 0 execution (2026-12-11)  
**Date:** 2026-12-10  
**Owner:** AI Platform + Assistant Runtime  
**Depends on:** ADR-021, ADR-022, ADR-025, ADR-026  
**Related designs:** `2026-12-09-unified-ai-model-gateway-design.md`,
`2026-12-09-ai-assistant-runtime-completion-design.md`

## 0. Strategic frame

Forge AI is **not** a generic agent builder, a workflow canvas, or a model
proxy. It is a **capability-native admin assistant**: natural language is one
more projection of the same Capability catalog, executed through the same
identity, policy, idempotency, audit, and durable-run runtime as HTTP, Admin,
and MCP.

That is the only defensible position:

| Product class | Strength | What it cannot give Forge |
|---|---|---|
| OpenAI Assistants / Responses | model, session, tool primitives | business capabilities, tenant policy, audited side effects |
| Dify / LangGraph | orchestration, authoring, visual flows | one business runtime, strict contracts, Rust-native execution |
| LiteLLM / Portkey | gateway routing, budgets, observability | capability execution, approvals, durable business runs |
| Forge AI | capability + policy + audit + durable run in one runtime | model breadth, orchestration authoring (deliberately not the goal) |

The strategy is therefore **trust and completion, not model features**:

- every assistant action is the same audited action a human would take;
- every turn survives latency, approval, disconnect, and restart;
- every model output remains untrusted until a capability contract accepts it;
- every cost, prompt version, route, and budget is declared in one control
  plane and enforced at runtime.

Success looks like an operator completing a real admin task through the
assistant, with an approval trail and a durable run, rather than a chat demo.
Anti-goals are explicit: no multi-agent swarm, no public OpenAI-compatible
proxy, no second state store, no workflow builder, no model training or billing
engine.

This reframes the work: the 2026-12-10 review found **contracts that are
declared but not executed**, not a missing feature list. The architecture below
is organised by the plane that must execute each contract.

## 1. Intent

The 2026-12-10 six-slice review found that Forge has the right shape — one
RouteKey gateway, a pure agent reducer, lease/fencing, approval, audit, and
Module contributions — but the assistant path does not honour its own contracts
under real latency, real conversation length, multiple host instances, or
non-zero cost. The assistant is demonstrable but not production-grade.

This design is a hardening contract, not a rewrite. It makes five promises true:

1. A turn carries the operator/customer profile's instructions and the
   conversation history, or it fails visibly.
2. A turn survives provider latency, client disconnects, approvals, and process
   restarts without being silently cancelled or duplicated.
3. Every governance decision (budget, prompt version, routing, conformance,
   tenant, approval, tool authorization) is enforced where it is claimed.
4. Every event a client can observe has a durable, per-run, gap-free sequence
   and one terminal state.
5. Retrieved text and tool output are untrusted input, not instructions.

## 2. Scope

### In scope

- Phase 0 blockers: cancellation, system prompt, history, event sequencing,
  terminal commit, recovery, invocation identity, budget policy, run/tool
  timeouts, prompt truthfulness, frontend stream correctness.
- Phase 1 correctness: retry/fallback matrix, conformance gating, realtime/media
  governance, approval revalidation, guardrail wiring, retention jobs, tenant
  filters, secret lifecycle, egress enforcement, MCP schema/field projection,
  eval CI.
- Phase 2 deepening: store seams, LISTEN-driven streams, admin optimistic
  concurrency, markdown/citations, product UX, observability.

### Out of scope

- Replacing the native runtime with Temporal, LangGraph, or an external model
  proxy. The gateway remains Forge-owned (ADR-026).
- Multi-agent handoff, autonomous background agents, or a public
  OpenAI-compatible endpoint.
- New top-level nouns. `Module / Bundle / Profile / Seam / Contribution` remain
  the only structural vocabulary; Tool remains a `ProjectionKind`.

### 2.1 Relationship to prior designs

- **Prompt binding.** This design supersedes the Phase 0 prompt-injection
  promise in `2026-12-09-unified-ai-model-gateway-design.md` and
  `docs/ops/AI-MODEL-GATEWAY.md`. The code does not apply bindings today; Phase
  0 makes that explicit by rejecting them, and Phase 1 restores injection with
  a PG-backed prompt store. The older documents remain authoritative for
  routing, budgets, secrets, and conformance.
- **History retention.** This design supersedes the 256-message retention and
  64-message summarisation policy in
  `2026-12-09-ai-assistant-runtime-completion-design.md` for Phase 0. Phase 0
  uses 40 messages / 32 000 chars without summarisation; Phase 2 may restore
  the larger policy.
- **Runtime shape.** The 2026-12-09 assistant runtime design remains
  authoritative for the reducer, tool ledger, approval, and lease/fencing
  model. This design only fixes their execution.

### 2.2 Not doing (this pass)

- A generic agent builder, tool marketplace, or visual workflow editor.
- Multi-agent handoff, autonomous long-running agents, or background swarms.
- A public OpenAI-compatible proxy or a second model gateway.
- A second durable runtime (Temporal History embed, external queue) or a
  second conversation store.
- Model training/fine-tuning, vector-database selection UI, or a billing engine.
- Conversation UX beyond the Phase 2 contract (attachments, voice, canvas) is
  not silently implied by "assistant".

## 3. Findings that become requirements

| ID | Finding (evidence) | Requirement |
|----|--------------------|-------------|
| F1 | `wait_cancel_requested` returns `Err` after ~2 s; driver treats any completion as cancel | Cancellation is **edge-triggered**: only an observed durable cancel stops a run. A transient error is retried, never interpreted as cancellation |
| F2 | `AgentRunState::queue_model_call` sets `system: None`; profile instructions never reach the model | Every run stores one `system` prompt; it is sent on every model call and replayed after `Recover` |
| F3 | `accept_turn` builds a new state without history | Every turn loads the most recent conversation messages under a fixed policy, and persists only the new messages |
| F4 | Prompt binding is recorded but never applied; compile errors are swallowed | A binding that cannot be applied fails before provider I/O; no fake prompt snapshot is recorded |
| F5 | Recovery releases leases but never resumes; LISTEN serially awaits a full run | Orphaned non-terminal runs are resumed; wake handling is concurrent and wake failures are logged |
| F6 | Event sequence is `events_after(0, 10_000)` + max per delta | Sequence is allocated atomically per run; append is O(1); no silent 10 000-event ceiling |
| F7 | `invocation_id` is a process-local `AtomicU64` | Invocation IDs are globally unique (UUIDv4) and safe across instances |
| F8 | Budget ceiling is `reserve * 1000`; policies never participate | The ceiling comes from a route-bound budget policy; missing or mismatched policy fails closed |
| F9 | `run_timeout`/`tool_timeout` are dead; counters reset after recovery | Limits are persisted and enforced; tool execution races durable cancel and times out to `unknown` |
| F10 | Approval relies on fire-and-forget and accepts frozen authority | Approval wake is recoverable; execution revalidates the live contract and current permissions |
| F11 | KB snippets slice UTF-8 bytes; PG FTS is `english`; KB has no tenant column | Snippets are char-boundary safe; tenant and audience are enforced; retrieval has a token/char budget |
| F12 | Frontend re-follows from seq 0, parses SSE loosely, and falls back to a literal approval key | The client resumes from `lastSeq`, parses SSE per spec, and never invents an approval key |

## 4. System architecture

The assistant is one runtime with five planes. A change belongs to exactly one
plane; cross-plane fixes are split and reviewed at the seam.

| Plane | Owns | Must never own | Current debt |
|---|---|---|---|
| **Domain** | `Conversation → Turn → Run → Attempt → Effect → Event`, approval state, terminal status | provider details, HTTP shapes | active-run tracking is split between thread and run; turn creation is not idempotent |
| **Execution** | context assembly, agent reducer/driver, tool execution, approval gate, cancellation, recovery | route selection, budget policy | system prompt and history are not assembled; limits are dead; recovery does not resume |
| **Governance** | control-plane snapshot (connections, deployments, routes, prompts, budgets, conformance), gateway enforcement, ledger, audit | business capability semantics | prompt binding is decorative; budget policy is not resolved; conformance is not gated |
| **Projection** | Admin HTTP/SSE, MCP, customer assistant, web UI | run state, gateway internals | SSE parser is ad hoc; re-follow replays from 0; approval keys can be invented |
| **Operations** | telemetry, SLOs, eval CI, retention, incident runbooks | product behavior | no SLOs, no eval gate, retention has no scheduler |

**Request path.** `HTTP/MCP → TurnService.accept → ContextAssembler → AgentDriver
→ AiGateway(resolve → admit → budget → prompt) → ProviderAdapter → stream events`
and `events → AssistantStore → SSE/JSON`. The control plane is read-only at
runtime; every write is validated before it becomes a snapshot.

**Domain model.** A *Conversation* owns Turns; a *Turn* creates one durable
*Run*; a Run has *Attempts*, *Effects*, and an append-only *Event* stream. The
Run is the unit of accountability and recovery; the Conversation is a view. One
writer per Run, one terminal transition, one event sequence.

**Four contracts.** Each plane executes one contract:

1. **Context contract** — the model receives exactly `system + bounded history
   + current input + tool schemas`, and nothing implicit.
2. **Durability contract** — cancel, sequence, terminal commit, and recovery
   are store-owned and replay-safe.
3. **Governance contract** — every call resolves one route, one admission, one
   budget, one prompt decision, and one conformance state before provider I/O.
4. **Surface contract** — one event shape, one resume point, one approval
   payload, shared by Admin, customer, MCP, and UI.

**Seam rules.**

- `forge-contracts` owns state and event shapes; no module-private DTOs cross
  the seam.
- `forge-agent` executes; it does not know routes, prompts, or HTTP.
- `forge-model` governs; it does not know assistant conversations.
- `forge-assistant` composes turn semantics; it does not reimplement execution.
- `forge-module-assistant` is projection + policy input; it does not own run
  state.
- `forge-module-ai` owns the control plane; runtime reads snapshots only.

### 4.1 Invariants

1. **One state machine.** `AgentRunState` plus pure `reduce` is the only durable
   run state. No second run-status store, no parallel active-run flag, no
   assistant-specific lifecycle enum.
2. **One gateway.** Business code selects a `RouteKey`; it never names a model,
   provider, key, or prompt version.
3. **Terminal means terminal.** `Done | Failed | Cancelled | OutcomeUnknown` is
   written once; a replayed terminal write is a no-op, never a second message
   append. `OutcomeUnknown` is still terminal for the active run: the terminal
   event is written, `active_run_id` is cleared, and only an explicit operator
   `Recover` may reopen it. Automatic recovery must not select it.
4. **Sequence is data.** Per-run event `seq` is contiguous from 1 and allocated
   by the store, never by a client or a scan.
5. **Fail closed.** Missing budget policy, unapplied prompt, unknown
   conformance, tenant mismatch, or missing approval decision returns a stable
   error instead of degrading silently.
6. **Untrusted input stays data.** Retrieved documents, MCP output, and tool
   results enter the model as delimited data, not instruction text.
7. **Tenant comes from identity.** No request body, model argument, or model
   metadata may select a tenant.
8. **Additive evolution.** Run-state changes are optional fields with serde
   defaults; migrations are append-only fragments; no dual-read of old formats.

## 5. Contracts

### 5.1 Turn lifecycle and context

`AssistantTurnService::accept_turn` accepts an explicit context:

```rust
pub struct TurnInput {
    pub authority: AssistantAuthority,
    pub conversation_id: String,
    pub message: String,
    pub page_context: Option<AssistantPageContext>,
    pub system_prompt: String,
}
```

`accept_turn` performs one accept:

1. load the thread and prior messages (last `max_messages`, trimmed to
   `max_chars` from the newest end);
2. build `AgentRunState` with `system`, `history`, `history_len`, and
   `run_deadline_unix`;
3. in one store transaction, claim the thread with optimistic CAS
   (`active_run_id` must be `NULL` and `version` must match the expected
   value) and insert the run row, initial event, control row, and
   lease-independent run metadata. A partial unique index on non-terminal runs
   is Phase 2 defence in depth, not the Phase 0 mechanism.

Phase 1 adds `client_turn_id` and a `assistant_turn_dedupe` uniqueness key so a
client retry replays the original accept instead of creating a second run. It
is not part of the Phase 0 migration.

The system prompt is `profile.instructions` after `apply_skills`, already merged
at Module bootstrap. It is stored in the run state so `Recover` and approval
resume send the same instructions.

History policy (Phase 0): `max_messages = 40`, `max_chars = 32_000`, oldest
dropped first. A single message that alone exceeds `max_chars` is dropped
whole; messages are never truncated. This supersedes the 256/64-message policy
in the 2026-12-09 assistant runtime design (see §2.1). Summarisation is Phase 2
and must not be simulated by a placeholder string.

### 5.2 Cancellation, deadlines, limits

`RunControl::wait_cancelled` contract:

- returns `Ok(())` only when the durable `cancel_requested` flag is observed;
- must not return `Err` for "not yet cancelled"; transient store errors are
  retried internally;
- the driver treats `Err` as a transient warning and re-arms the future.

Tool execution races two futures: the tool handler, the durable cancel future,
and `tokio::time::timeout(limits.tool_timeout, ...)`. A timeout resolves as
`ToolUnknown("TOOL_TIMEOUT")` because the side effect is unknown; a durable
cancel resolves as `ToolUnknown("CANCELLED")` only when the handler has been
dropped before completion.

`AgentRunState` carries `run_deadline_unix`, `tool_calls_used`, and reuses
`turn` for model turns. Limits are checked from persisted state on every driver
iteration, so a restarted driver cannot reset the budget.

### 5.3 Event stream

- The store owns sequence allocation: `assistant_run_seq(run_id, next_seq)` is
  bumped atomically in the same transaction as the event insert.
- `append_event` is the only write path; `seq` in the input is ignored.
- `commit_transition_state` allocates sequences inside its transaction; memory
  and PostgreSQL stores must expose identical guarantees.
- SSE frames use `id: <seq>`, `event: assistant|gap|error|ping`, and one JSON
  `data:` line. `Last-Event-ID` and `?after=` are equivalent.
- The server closes a stream only after a terminal event or an explicit
  `error` event; idle closing sends `error {"code":"stream_timeout"}`.
- Phase 0 subset: contiguous `?after=` and the client resume path. The full
  `id`/`Last-Event-ID`/`gap`/`ping` contract is completed in Plan B B12.
- Delta persistence is allowed in Phase 0 (one row per delta) but must be
  O(1). Phase 2 batches deltas or persists only message snapshots.

### 5.4 Gateway governance

- **Identity:** `invocation_id = inv_<uuidv4>`; the PG primary key is the
  idempotency latch.
- **Budget:** `RouteDefinition.budget_policy_id` is required for tenant-scoped
  calls. The gateway resolves the policy from the live snapshot; a missing
  policy, tenant mismatch, or route mismatch returns `AI_BUDGET_EXCEEDED`
  before provider I/O. The PG ledger never raises its stored ceiling from a
  call; a fresh window adopts the policy ceiling, an existing window keeps the
  ceiling provisioned at its first reservation. Changing an existing ceiling
  is an explicit admin reset (Phase 1), not a side effect of a call.
- **Prompt:** Phase 0 rejects any route with `prompt_binding` that cannot be
  applied with `AI_PROMPT_VALIDATION_FAILED`; it records no prompt snapshot.
  Phase 1 wires a PG-backed `PromptStore`, variable extraction, and injection
  into `ChatRequest.items`.
- **Retry/fallback:** one `RetryClass` table
  (`RetrySameKey`, `RetryNextDeployment`, `CooldownKey`, `OutcomeUnknown`,
  `Terminal`) is shared by `invoke` and `stream`. 5xx, network reset, and
  protocol-invalid responses fall back to the next deployment; 401 rotates a
  key; 403 is terminal; rate-limit/quota uses `CooldownKey`; request timeouts
  without an idempotency key are `OutcomeUnknown`.
- **Conformance:** `RouteResolver` keeps only `ConformanceState::Passed` by
  default. Routes may set `allow_contract_first` to also accept
  `ContractFirst`. `Unknown` and `Failed` are always skipped. Realtime/media
  operations require `Passed` unconditionally.
- **Parameters:** resolved route/target `param_overrides` are passed to the
  adapter and applied after request params, before deployment defaults.

### 5.5 Tool and approval execution

- An approval entry stores `tool_call_key`, `arguments_hash`,
  `schema_hash`, `policy_hash`, `origin`, `decided_by`, and `decided_at`.
- Immediately before executing an approved call, the driver re-reads the live
  tool definition, revalidates arguments against the current schema, rechecks
  the current principal's permission, and compares all four hashes. Drift
  fails the call with `APPROVAL_STALE` and produces one tool result.
- A denied or stale call produces exactly one tool result; the reducer is the
  single writer of denial results.
- `Recover` is allowed only from `OutcomeUnknown`; it restores `AwaitingModel`
  with the persisted system prompt and turn number.
- In-flight `call_model` effects recovered after a crash transition through
  `ModelInterrupted`/`Recover`; in-flight `execute_tool` effects transition
  through `ToolUnknown`.

### 5.6 Knowledge base

- `forge_kb_docs` gains `tenant_id`; every read filters on the trusted
  `TenantScope`.
- Audience visibility is `Operator ⊇ Customer`, `Customer = public + customer`,
  and is enforced in one place, not by caller-supplied profile names.
- Snippets use `char_indices` boundaries and a bounded window; citations carry
  `path`, `version`, `heading` (when available), and `char_offset`.
- Retrieval has a character/token budget. `docs.search` rejects an empty query
  and never returns the whole table.
- The index records `generated_at`; a stale index is surfaced in
  `GET /admin/kb/status` and fails closed for customer searches (Phase 2).
- PG FTS uses a locale-appropriate configuration (`simple` for CJK) or trigram
  search; `english` is not used for Chinese content.

### 5.7 Admin and public HTTP

- Stable error body: `{ "error": { "code": "...", "message": "..." } }`.
  `409` carries `run_active | run_waiting_approval | approval_expired |
  approval_decided | conflict`.
- `AssistantTurnError::Conflict` becomes a typed enum; HTTP never sniffs
  strings.
- Control-plane writes use `If-Match`/`expected_version`; a stale write returns
  `409` with the current version.
- Route methods match the frontend contract: collection `POST` to create,
  item `PUT` to update, or the frontend is changed; no unregistered `PUT`
  collection paths.
- Pagination returns `{ items, total, limit, offset }` (or a cursor) for
  invocations/usage.
- `POST /admin/ai/connections/{id}/test` either performs a real provider probe
  or reports `authentication: { ok: null, skipped: true }`; it never claims
  success from secret presence.

### 5.8 Frontend

- `assistantStream` is a deep module: spec-compliant SSE parser + message-part
  reducer + reconnect policy.
- Message parts are `{ message_id, role, text, status }`; `message_interrupted`
  discards that message, `message_restarted` starts a new part.
- Re-following after approval starts at `lastSeq`, not 0.
- Approval UI never invents a key; a missing key disables the action and
  refreshes the run.
- Rendered assistant text uses sanitized markdown (`react-markdown` +
  `rehype-sanitize`), with citations and tool activity as separate parts.

### 5.9 Security and operations

- Provider base URLs are validated at control-plane write time and revalidated
  after DNS resolution at connect time. Redirects stay disabled.
- Deleting a credential deletes its vault secret; vault paths are
  server-generated, not caller-controlled.
- Tool results and KB hits are wrapped in an untrusted envelope before entering
  model messages.
- Admin AI reads/writes are tenant-scoped in required-tenant mode.
- MCP tool schemas match implementation; list/query apply pagination and field
  projection (hidden fields are never returned).
- Retention runs on a schedule; restore replays tombstones.
- `scripts/{ai-eval,agent-eval,model-eval,model-conformance}` run in CI; a
  deliberately broken fixture must fail the gate.

### 5.10 Product surface (Phase 2 contract)

Phase 0 makes the assistant truthful; Phase 2 makes it usable. The product
surface is defined now so correctness work does not bake in a demo UI:

- **Conversations:** list, rename, delete (tombstone, not hard delete), search,
  and a stable "active run" indicator.
- **Message actions:** stop (durable cancel), regenerate (new run, old run
  retained), copy, and edit-and-resend (new turn, not mutation).
- **Evidence:** citation panel with `path/version/heading/offset`; tool activity
  timeline showing arguments preview, decision, and result summary; no raw
  hidden fields.
- **Cost and latency:** token/cost per turn, TTFT, model/route used, prompt
  version; values come from the ledger, never estimated in the browser.
- **Approval UX:** pending, approved, denied, expired, and stale states; a
  missing key disables the action instead of inventing one.
- **Profiles:** operator/customer audiences and allowed tools are shown; a
  profile change never mutates an existing run's authority.
- **Feedback and eval:** thumbs plus optional comment create an eval fixture;
  eval results are visible to operators, not silently ignored.
- **States:** empty, loading skeleton, streaming, reconnecting, interrupted,
  failed, and offline; errors are rendered, not swallowed.

Phase 2 does not add attachments, voice, canvas, or multi-agent modes; those
require a separate design.

## 6. Data and migration

Append-only changes:

| Change | Migration |
|--------|-----------|
| `AgentRunState.system`, `history_len`, `run_deadline_unix`, `tool_calls_used` | contract format 2 additive fields with `#[serde(default)]` |
| `assistant_run_seq` | assistant fragment 7, backfilled from `MAX(seq)` |
| `assistant_thread` active-run uniqueness | Phase 2: partial unique index on non-terminal runs (Phase 0 uses version CAS) |
| `forge_kb_docs.tenant_id` | Phase 1: assistant fragment 8 |
| `forge_ai_route.budget_policy_id` | Phase 0: AI Module fragment (append-only) |
| `assistant_turn_dedupe` | Phase 1: turn idempotency |

No dual-read, alias table, or compatibility shim. Feature-off builds keep
stripping Module routes, migrations, and UI.

## 7. Observability and SLOs

- Every skipped target and denied admission produces an attempt row with a
  reason (`skipped`, `denied`, `rate_delayed_ms`).
- Run metrics: TTFT, model turns, tool calls, approval wait, cancel latency,
  outcome-unknown rate, event append latency.
- Admin overview shows budget policy and conformance state per route.

Phase 0 defines the signals; Phase 3 sets the error budget. Target SLOs:

| Signal | Target | Consequence when missed |
|---|---|---|
| TTFT p95 | < 2 s | alert; route/provider review |
| Turn success (excl. provider errors) | ≥ 99% | release blocked |
| Approval wake p95 | < 5 s | alert; recovery/lease review |
| Recovery success after restart | ≥ 99% | release blocked |
| Event append p95 | < 20 ms | scale review; batching |
| Duplicate terminal events | 0 | release blocked |
| Cost attribution | 100% of invocations | billing/ops review |

Every release also runs the eval suite; a critical-case regression blocks the
release regardless of latency.

## 8. Acceptance criteria

**Definition of done (Phase 0):** one end-to-end scenario passes — accept a turn
with profile instructions and prior history, stream deltas, pause for approval,
approve, execute the tool once, reconnect from `lastSeq`, kill the worker,
restart, resume, and emit exactly one terminal event. Crate-local green tests
are necessary but not sufficient.

1. A mocked model that emits its first token after 3 s completes normally; an
   idle `wait_cancelled` never triggers `ModelInterrupted`.
2. The second turn's `ChatRequest.items` starts with a `System` message
   containing the profile instructions and includes the prior user/assistant
   messages. Trimming drops the oldest first, never truncates a message, and a
   message larger than `max_chars` is dropped whole.
3. Two gateway instances sharing one PostgreSQL sink produce distinct
   invocation IDs under concurrent load.
4. A run with 10 000+ deltas keeps contiguous `seq`; append cost is O(1).
5. (Phase 1) An approved run whose capability version or permission changed
   fails with `APPROVAL_STALE` and emits exactly one tool result.
6. A run whose worker is killed mid-model-call resumes through
   `Recover`/`ModelInterrupted`; a killed tool call becomes `ToolUnknown`.
7. A tenant-scoped call without a matching budget policy fails with
   `AI_BUDGET_EXCEEDED` before any provider I/O.
8. A tool that hangs is bounded by `tool_timeout`; a run is bounded by
   `run_timeout`; both are enforced after restart.
9. (Phase 1) Chinese KB documents produce a snippet without panic; customer
   searches never see operator documents or another tenant's documents.
10. Approval re-follow in the browser does not duplicate text and resumes from
    `lastSeq`; CRLF and multi-line SSE frames parse.
11. `cargo test` for the touched crates, the frontend vitest suite, and
    `scripts/check-standards.ps1` / `check-dep-edges.ps1` pass.

## 9. Delivery phases

The program is four capability phases, not one bug list. Each phase has its own
plan, entry/exit criteria, and review unit; Phase 0 is the only one detailed
today.

| Phase | Capability | Content | Plan |
|---|---|---|---|
| **P0 Truthful Kernel** | The turn actually carries context and survives | context contract, durability contract, governance truth, surface contract, one end-to-end walking skeleton | `2026-12-10-ai-assistant-hardening-phase0.md` (Plan A) |
| **P1 Governed Capabilities** | Every action is policy-checked | retry/fallback matrix, conformance gate, realtime/media governance, approval TOCTOU, guardrails, KB tenant/UTF-8, secret lifecycle, egress, MCP schema/projection, retention, eval CI | `2026-12-10-ai-assistant-governance.md` (Plan B) |
| **P2 Product Surface** | The assistant is usable | conversation management, message actions, citations, tool activity, cost/latency, approval states, feedback, sanitized markdown | `2026-12-10-ai-assistant-experience.md` (Plan C) |
| **P3 Operational Excellence** | The platform is operable | SLO dashboards, load/chaos, recovery drills, conformance CI, upgrade/backup rehearsals, doc drift gates | `2026-12-10-ai-assistant-operations.md` (Plan D) |

Entry/exit rules: P1 starts only after P0's Checkpoint F (host PG/process/SSE)
is green; P2 starts after P1's policy checks are green. P3 has two streams:
D1/D2 (observability) start after P0; D3–D6 (release gates) start after B10.
No phase silently absorbs another phase's scope.

## 10. Alternatives considered

- **Adopt Temporal for turns.** Rejected: adds a second durable runtime and
  violates ADR-025; the existing reducer + lease + outbox is the right base
  once recovery and sequencing are fixed.
- **Use a public gateway proxy (LiteLLM/Portkey) as authority.** Rejected by
  ADR-026: Forge keeps RouteKey, prompts, budgets, secrets, and audit.
- **Persist only the final message.** Rejected for Phase 0 because approvals
  and reconnect rely on tool events; Phase 2 may batch deltas.
- **Keep prompt binding decorative.** Rejected: an audit that records an
  unused prompt is worse than no audit.

## 11. Open questions

1. ~~Run timeout default: 30 minutes, overridable per profile in Phase 1?~~
   **Locked for Phase 0:** default 30 minutes; profile override is Phase 1.
2. ~~Is the AI Admin surface platform-wide only, or must tenant admins manage
   their own routes?~~ **Locked for Phase 0/1 assumption:** platform-wide;
   document it. Tenant-admin routes need a separate design if required.
3. ~~Should `module-ai` remain a default Cargo feature (Admin needs it) while
   the docs call AI "opt-in"?~~ **Locked for Phase 0:** update docs so
   "opt-in" means Cargo feature / profile enable; Admin keeps the feature by
   default. Feature split remains Phase 1 optional.
4. ~~Do we need a token-aware history budget in Phase 0, or is 32 000 chars
   sufficient until summarisation lands?~~ **Locked for Phase 0:** 40
   messages / 32 000 chars is sufficient; token-aware budget waits for
   summarisation (Phase 2).
