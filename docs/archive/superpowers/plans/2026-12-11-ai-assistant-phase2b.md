> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Plan C2 — AI Assistant Phase 2 Deepening

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` (if available) or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Close the Phase 2 items that Plan C deliberately deferred: store
seams, push-based event streams, the active-run invariant, KB freshness, search,
profiles, message parts, and eval visibility.

**Architecture:** Structural work, not new product scope. Introduce narrow store
ports behind the existing facade, add PostgreSQL `LISTEN/NOTIFY` as an
optimization with polling fallback, and make invariants explicit in schema and
tests. No second state store, no second event bus, no new UI framework.

**Tech Stack:** Rust 2021, SQLx/PostgreSQL, Axum SSE, React 19, TanStack Query,
Vitest.

**Spec:** `docs/superpowers/specs/2026-12-10-ai-assistant-hardening-design.md`
(§2, §5.3, §5.6, §5.10, §6)

## Entry Criteria

Plans A/B/C are merged; spec §5.10 is green. Phase 2b starts only after the
Phase 0 Checkpoint F host gate (PG + process + SSE) is green.

## Global Constraints

- Keep `AssistantAgentStore` as the facade; split ports behind it, update
  callers only where a narrower bound is useful.
- No behaviour change in C2-1; it is a refactor with identical external tests.
- `LISTEN` is an optimization: polling remains the correctness fallback.
- Migrations are append-only fragments; current assistant max is checked before
  adding (`crates/modules/forge-module-assistant/src/migrations.rs`).
- Search/profile/message-part changes stay projection-first; no new run state.
- Do not commit unless the user explicitly asks.

## Review Focus

- The split ports compile against both memory and PG stores, and every existing
  `AssistantAgentStore` test still passes.
- Killing the `LISTEN` connection falls back to polling without duplicate
  events or missed terminal frames.
- Two concurrent `accept_turn` calls for one conversation cannot create two
  active runs at the database level.
- A stale KB index refuses retrieval with a stable code instead of serving old
  content.
- Conversation search scopes by scope/actor/audience and never leaks another
  tenant.

## Risks

| Risk | Mitigation |
|------|------------|
| Trait split churn | C2-1 is mechanical; blanket impl; no call-site changes unless a bound needs narrowing |
| LISTEN missed notifications | Poll every 1 s as fallback; terminal/watermark still authoritative |
| Partial unique index blocks existing data | Preflight query; fail migration if duplicates exist |
| KB status hides all results | `stale` is explicit; operators see the reason and reindex path |
| Message parts rewrite history | Parts are additive; old messages project as one part |

## File Map

| Area | Files |
|---|---|
| Store ports | `forge-assistant/src/agent_store.rs`, `pg_agent_store.rs`, `turn.rs` |
| LISTEN | `pg_agent_store.rs`, `modules/forge-module-assistant/src/http/operator.rs`, `schema.rs` |
| Active-run index | `modules/forge-module-assistant/src/migrations.rs`, `tests/migrations.rs` |
| KB freshness | `forge-assistant/src/sources/docs.rs`, `tests/kb.rs` |
| Search/profiles | `forge-assistant/src/agent_store.rs`, `modules/.../http/operator.rs`, `web/src/modules/ops/assistant/*` |
| Message parts | `forge-assistant/src/agent_store.rs`, `events.rs`, `web/src/modules/ops/assistant/*` |
| Eval visibility | `modules/forge-module-ai/src/routes.rs`, `web/src/modules/ops/assistant/*` |

---

## Task C2-1: Split the store into narrow ports

**Files:** `forge-assistant/src/agent_store.rs`,
`pg_agent_store.rs`, `turn.rs`, `tests/turn.rs`,
`crates/modules/forge-module-assistant/tests/agent_store.rs`.

**Interfaces:**
- Produces: `ThreadStore`, `RunStore`, `EventStore`, `LeaseStore`,
  `EffectStore` traits.
- Keeps: `pub trait AssistantAgentStore: ThreadStore + RunStore + EventStore +
  LeaseStore + EffectStore` with a blanket impl.
- No call-site change in this task.

- [ ] **Step 1: Add a compile-only seam test** that accepts
  `&dyn ThreadStore` and `&dyn EventStore` and passes a
  `MemoryAssistantAgentStore`.
- [ ] **Step 2: Run** `cargo test -p forge-assistant --test turn store_ports`
  Expected: FAIL (traits missing).
- [ ] **Step 3: Move signatures** into the five traits; keep
  `AssistantAgentStore` as the supertrait facade; implement the facade for both
  stores with one blanket impl or explicit impls.
- [ ] **Step 4: Run** `cargo test -p forge-assistant --test turn` and
  `cargo test -p forge-module-assistant --test agent_store`.
  Expected: PASS, no behavior change.
- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C2-2: LISTEN-driven event stream with polling fallback

**Files:** `pg_agent_store.rs`, `schema.rs`,
`modules/forge-module-assistant/src/http/operator.rs`,
`apps/forge-admin/server/tests/assistant_runtime.rs`.

**Interfaces:**
- Produces: `AssistantAgentStore::wait_events(run_id, after, timeout) ->
  Vec<AssistantRunEvent>` for PG (`LISTEN assistant_run_event` + one query);
  memory falls back to sleep+poll.
- Produces: `assistant_run_wake` payload `{run_id, seq}`.
- Keeps: `?after=` and `Last-Event-ID` semantics from B12.

- [ ] **Step 1: Write a failing host test** that appends an event while the
  stream is idle and asserts the frame arrives before the 1 s polling tick.
- [ ] **Step 2: Run** `cargo test -p forge-admin-server --test assistant_runtime listen`
  Expected: FAIL.
- [ ] **Step 3: Implement** a dedicated `PgListener` connection, trigger on
  `assistant_run_event` insert, and fall back to `events_after` when the
  listener drops. Never buffer more than the watermark query.
- [ ] **Step 4: Run** the host test plus
  `pnpm -C apps/forge-admin/web test -- web/tests/admin/assistant-event-stream.test.ts`.
  Expected: PASS.
- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C2-3: Database-enforced single active run

**Files:** `modules/forge-module-assistant/src/migrations.rs`,
`tests/migrations.rs`, `pg_agent_store.rs`, `tests/pg_agent_store.rs`.

**Interfaces:**
- Migration fragment: partial unique index
  `assistant_active_run (scope_key, actor_user_id, audience, conversation_id)
  WHERE active_run_id IS NOT NULL` on `assistant_thread` is not the invariant;
  the invariant is one non-terminal run per conversation in `forge_agent_runs`:
  `CREATE UNIQUE INDEX ... ON forge_agent_runs (scope_key, actor_user_id,
  conversation_id) WHERE status IN
  ('awaiting_model','awaiting_tools','awaiting_approval','running','outcome_unknown')`.
- `accept_turn` maps a unique violation to the existing typed `run_active`
  conflict.

- [ ] **Step 1: Write failing tests** for two concurrent accepts and for a
  terminal run allowing a new run.
- [ ] **Step 2: Run** `cargo test -p forge-module-assistant --test migrations`
  and the PG test. Expected: FAIL.
- [ ] **Step 3: Add a preflight duplicate query; fail the migration with the
  duplicate keys if any.** Then create the index and map `23505` in
  `accept_turn` to `run_active`.
- [ ] **Step 4: Run** `cargo test -p forge-module-assistant --test migrations`
  and `cargo test -p forge-assistant --features postgres --test pg_agent_store`.
  Expected: PASS.
- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C2-4: KB freshness and stale retrieval refusal

**Files:** `forge-assistant/src/sources/docs.rs`,
`modules/forge-module-assistant/src/migrations.rs`, `tests/kb.rs`.

**Interfaces:**
- Schema: `status TEXT NOT NULL DEFAULT 'ready' CHECK (status IN
  ('ready','indexing','stale'))`, `indexed_at_unix BIGINT NOT NULL DEFAULT 0`.
- `DocsToolSource::search` returns `KB_STALE` when the selected corpus is
  `stale` or `indexing`; operators get `reindex` guidance.

- [ ] **Step 1: Write failing tests** for stale/indexing refusal and a ready
  hit after reindex.
- [ ] **Step 2: Run** `cargo test -p forge-assistant --test kb`
  Expected: FAIL.
- [ ] **Step 3: Implement** the status column, set `indexing` before a bulk
  index and `ready` after, and fail closed on stale/indexing.
- [ ] **Step 4: Run** `cargo test -p forge-assistant --test kb --test docs_source`.
  Expected: PASS.
- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C2-5: Conversation search and profile panel

**Files:** `forge-assistant/src/agent_store.rs`,
`modules/forge-module-assistant/src/http/operator.rs`,
`web/src/modules/ops/assistant/{page.tsx,api.ts,types.ts,ConversationList.tsx,ProfilePanel.tsx}`,
`web/tests/pages/assistant-conversations.test.tsx`.

**Interfaces:**
- `list_threads(..., q: Option<&str>)`: case-insensitive substring over
  `summary`, scoped by `(scope_key, actor_user_id, audience)`.
- `GET /admin/assistant/conversations?q=` returns the same shape.
- `GET /admin/assistant/profile` returns `{ audience, allowed_tools,
  profile_id }`; the panel never mutates authority.

- [ ] **Step 1: Write failing tests** for search scope, empty query = all, and
  profile display.
- [ ] **Step 2: Run** `cargo test -p forge-module-assistant --test operator_http search`
  and the vitest page test. Expected: FAIL.
- [ ] **Step 3: Implement** the query parameter and a read-only profile
  endpoint; render the panel.
- [ ] **Step 4: Run** the two commands plus `check:layers`. Expected: PASS.
- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C2-6: Message parts, interrupted/restarted, and eval visibility

**Files:** `forge-assistant/src/{agent_store,events}.rs`,
`modules/forge-module-assistant/src/http/operator.rs`,
`modules/forge-module-ai/src/routes.rs`,
`web/src/modules/ops/assistant/{page.tsx,types.ts}`,
`web/tests/pages/assistant-evidence.test.tsx`.

**Interfaces:**
- Message payload may carry `parts: [{ kind: "text"|"tool"|"citation",
  content, seq }]`; old messages project as one text part.
- `message_interrupted` drops the draft; `message_restarted` opens a new part.
- `GET /admin/ai/evals` returns recent eval fixtures/results for operators.

- [ ] **Step 1: Write failing tests** for a two-part message projection, an
  interrupted draft, a restarted part, and eval visibility.
- [ ] **Step 2: Run** the focused tests. Expected: FAIL.
- [ ] **Step 3: Implement** the payload projection, reducer events, and the
  read-only eval endpoint; keep the old payload valid.
- [ ] **Step 4: Run** `cargo test -p forge-assistant --test turn` and
  `pnpm -C apps/forge-admin/web test -- web/tests/pages/assistant-evidence.test.tsx`.
  Expected: PASS.
- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Checkpoints

- [ ] **C2-A (after C2-1):** store port tests green; no behavior change.
- [ ] **C2-B (after C2-2/C2-3):** LISTEN fallback test and concurrent accept
  test green; PG migration preflight passes.
- [ ] **C2-C (after C2-4/C2-5):** KB stale refusal and search scope tests green.
- [ ] **C2-D (after C2-6):** parts/eval tests green; `check:layers`,
  `check-standards`, `check-dep-edges`.

## Self-Review

- **Spec coverage:** §2 store seams (C2-1), §5.3 LISTEN (C2-2), §6 partial
  index (C2-3), §5.6 KB status (C2-4), §5.10 search/profiles/eval (C2-5/C2-6),
  §5.8 message parts (C2-6).
- **Placeholder scan:** each task has a failing test and a command.
- **Scope check:** six tasks; C2-1 and C2-3 are the risky ones; land them
  separately from UI work.