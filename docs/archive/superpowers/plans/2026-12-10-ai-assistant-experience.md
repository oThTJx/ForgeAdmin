> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Plan C — AI Assistant Product Surface

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` (if available) or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn the truthful kernel into a usable operator surface: conversations
are durable and manageable, messages have actions, evidence and cost are
visible, approval states are honest, and feedback feeds eval.

**Architecture:** Projection only. The backend adds read models and two write
endpoints over the existing `AssistantAgentStore` and `AssistantTurnService`;
the frontend adds focused components under `web/src/modules/ops/assistant`.
No run-state changes, no second cache, no new state machine.

**Tech Stack:** Rust 2021, Axum, SQLx/PostgreSQL, React 19, TanStack Query,
Ant Design, Vitest, `react-markdown` + `rehype-sanitize`.

**Spec:** `docs/superpowers/specs/2026-12-10-ai-assistant-hardening-design.md`
(§5.10)

## Entry Criteria

Plan B's policy gates are green; Plan A's end-to-end scenario is green. The
current page is `apps/forge-admin/web/src/modules/ops/assistant/page.tsx`; the
old `web/src/admin/modules/assistant` path no longer exists. Task C5 requires
Plan B Task B6 (`DocHit` / citation fields); do not start C5 before B6.

## Global Constraints

- TanStack Query owns page-resource caching; add explicit keys in
  `core/query/keys.ts`, do not add a second cache.
- Frontend layers: `app → layout → ui → runtime → core → spec`; pages live in
  `web/src/modules`. Run `pnpm -C apps/forge-admin/web run check:layers`.
- One event shape; do not add a UI-only event type.
- A regenerate creates a new run and retains the old one; it never mutates
  history.
- A missing approval key or citation is rendered as an error, not a fallback
  string.
- Markdown is sanitized; raw HTML is not rendered.
- No backend model calls from the browser; no cost estimation in the browser.
- Do not commit unless the user explicitly asks.

## Review Focus

- Reloading the page restores the conversation list and the selected
  conversation; no duplicate message bubbles.
- Clicking Stop while streaming leaves the run `cancelled` and the draft
  preserved as one assistant message.
- Regenerate produces a second run with the same user input; the old run is
  still readable.
- A tool result with two citations renders both, and the source path is
  clickable.
- An expired approval shows "expired", not a spinner.
- Markdown with `<script>` renders as text, not executable HTML.

## Risks

| Risk | Mitigation |
|------|------------|
| Conversation list exposes another user's threads | Every query scopes by `scope_key` + `actor_user_id`; test tenant/user isolation |
| Delete is irreversible | Tombstone `deleted_at`; history reads filter it; restore keeps tombstones |
| Regenerate duplicates side effects | New run, new approval, same `client_turn_id` namespace is not reused |
| Cost displayed from stale ledger | Summary reads the invocation ledger by id; unknown cost shows `—` |
| Markdown XSS | `rehype-sanitize` with a fixed schema; test `<script>` and `javascript:` |
| Query cache thrash on streaming | Streaming stays in local state; only conversation/run queries use TanStack |

## File Map

| Area | Files |
|---|---|
| Store read models | `forge-assistant/src/{agent_store,pg_agent_store}.rs`, `forge-module-assistant/src/migrations.rs` |
| HTTP | `forge-module-assistant/src/http/operator.rs`, `tests/operator_http.rs` |
| API client | `web/src/core/http/admin-api.ts`, `web/src/core/query/keys.ts` |
| Page | `web/src/modules/ops/assistant/{page.tsx,api.ts,types.ts,eventStream.ts}` |
| New UI | `web/src/modules/ops/assistant/{ConversationList,ToolTimeline,CitationCard,RunMeta,MarkdownMessage}.tsx` |
| Feedback | `forge-module-assistant/src/http/operator.rs`, `migrations.rs`, `page.tsx` |
| Tests | `web/tests/admin/assistant-*.test.ts(x)`, `web/tests/pages/assistant-*.test.tsx` |

---

## Task C1: Conversation list/rename/delete read models

**Files:** `forge-assistant/src/{agent_store,pg_agent_store}.rs`,
`forge-module-assistant/src/migrations.rs`,
`tests/agent_store.rs`, `tests/pg_agent_store.rs`.

**Interfaces:**
- Produces: `AssistantThreadSummary { conversation_id, summary, updated_at_unix,
  message_count, active_run_id, active_run_status }`.
- Produces: `AssistantAgentStore::list_threads(scope_key, actor_user_id, tenant,
  limit, before_unix) -> Vec<AssistantThreadSummary>`.
- Produces: `rename_thread(...) -> Result<()>`;
  `delete_thread(...) -> Result<()>` (tombstone).
- Schema: `assistant_thread.deleted_at_unix BIGINT NULL`; index
  `(scope_key, actor_user_id, deleted_at_unix, updated_at DESC)`.

- [x] **Step 1: Write failing tests**

1. Create three threads; list returns two newest, then the third with `before`.
2. Another actor/tenant sees none.
3. Rename changes `summary`; the old summary is gone.
4. Delete tombstones; list/history exclude it; a second delete is a no-op.
5. Message count matches the persisted rows.

- [x] **Step 2: Run and verify**

`cargo test -p forge-module-assistant --test agent_store conversation_list`
`cargo test -p forge-module-assistant --test pg_agent_store conversation_list`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add the column/index in migration fragment 10; backfill NULL.
- Memory: derive summaries from `threads` + `messages` under one lock.
- PG: `SELECT ... FROM assistant_thread t LEFT JOIN LATERAL (SELECT count(*)
  ...) m ON true WHERE ... AND deleted_at_unix IS NULL ORDER BY updated_at DESC
  LIMIT $n`.
- Rename updates `summary`, `version=version+1`, `updated_at`.
- Delete sets `deleted_at_unix` only if null; history/load/lease paths filter
  `deleted_at_unix IS NULL`.
- Use the same scope/actor predicates as `load_thread`.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-module-assistant --test agent_store --test pg_agent_store`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C2: Operator HTTP endpoints for conversations and run summary

**Files:** `forge-module-assistant/src/http/operator.rs`,
`forge-module-assistant/tests/operator_http.rs`,
`apps/forge-admin/web/src/core/http/admin-api.ts` (types only after C3).

**Interfaces:**
- `GET /admin/assistant/conversations?limit=&before=` →
  `{ items: AssistantThreadSummary[], next_before: number | null }`.
- `PATCH /admin/assistant/conversations/{id}` `{ summary }` → `{ ok: true }`.
- `DELETE /admin/assistant/conversations/{id}` → `{ ok: true }`.
- `GET /admin/assistant/runs/{id}` →
  `{ run_id, status, usage, model, route, prompt_version, latency_ms,
  cost_micros }`.

- [x] **Step 1: Write failing HTTP tests**

1. List returns 401 without a session, 403 without `assistant.chat`, and items
   for the owner.
2. Rename rejects an empty/overlong summary; delete is idempotent.
3. Run summary returns `404` for another actor; `cost_micros` is `null` when the
   ledger has no row.
4. A tombstoned conversation returns `404` on get.

- [x] **Step 2: Run and verify**

`cargo test -p forge-module-assistant --test operator_http conversation_routes`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add `get/delete/patch` handlers; use `CurrentUser`, `read_tenant_scope_from_identity`,
  and the same `AssistantAuthority` construction as `start_turn`.
- Validate `summary` 1..120 chars; trim.
- Run summary loads the state via `store.resolve_run` + `load_run_state`; reads
  `usage`, `metadata["model"]`, `metadata["route"]`,
  `metadata["prompt_version"]`, `metadata["latency_ms"]`, and
  `metadata["last_invocation_id"]`; cost comes from a new
  `InvocationSink::lookup(invocation_id) -> Option<InvocationFinish>`.
- Register routes in `operator_routes` with `RouteCatalog` metadata.
- Regenerate OpenAPI/admin spec only through the existing generator.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-module-assistant --test operator_http`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C3: Conversation rail in the assistant page

**Files:** `web/src/core/http/admin-api.ts`, `web/src/core/query/keys.ts`,
`web/src/modules/ops/assistant/{api.ts,types.ts,page.tsx,ConversationList.tsx}`,
`web/tests/pages/assistant-conversations.test.tsx`.

**Interfaces:**
- Produces: `adminApi.assistant.listConversations({ limit, before })`,
  `renameConversation`, `deleteConversation`.
- Produces: `queryKeys.assistant.conversations()`; keep
  `conversation(id)`/`run(id)`.
- Produces: `<ConversationList items selectedId onSelect onCreate onRename
  onDelete />`.

- [x] **Step 1: Write failing tests**

1. The rail renders items and selects one; selecting loads that conversation.
2. Create starts a new `ui-<id>` conversation and focuses the composer.
3. Rename/delete call the API and invalidate the list + conversation keys.
4. A deleted conversation disappears and the page falls back to a new one.

- [x] **Step 2: Run and verify**

`pnpm -C apps/forge-admin/web test -- assistant-conversations`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add API methods and explicit query keys; no local cache.
- `page.tsx` keeps `selectedId` in the URL query (`?c=`) so reload restores it;
  if absent, pick the first item or create a draft.
- `ConversationList` is presentational; mutations live in `page.tsx`.
- Use Ant Design `List`/`Dropdown`/`Modal`; labels go to
  `core/i18n/locales/{en,zh}/ops.ts`.
- Keep streaming state out of TanStack.

- [x] **Step 4: Run focused tests**

`pnpm -C apps/forge-admin/web test -- assistant-conversations`
`pnpm -C apps/forge-admin/web run check:layers`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C4: Stop, regenerate, copy, edit-and-resend

**Files:** `forge-assistant/src/{turn,agent_store}.rs`,
`forge-module-assistant/src/http/operator.rs`,
`web/src/modules/ops/assistant/page.tsx`, tests.

**Interfaces:**
- Produces: `AssistantTurnService::regenerate(authority, conversation_id) ->
  TurnAccept` using the last user message, appending no duplicate user message.
- Produces: `POST /admin/assistant/conversations/{id}/regenerate`.
- UI actions: `stop` (existing cancel), `regenerate`, `copy`, `edit` (new turn).

- [x] **Step 1: Write failing tests**

1. Regenerate after a completed turn creates a new run, reuses the last user
   message, and does not add a user message.
2. Regenerate during an active run returns `409 ACTIVE_RUN`.
3. Stop cancels the active run and leaves one interrupted assistant message.
4. Copy writes the exact assistant text; edit sends a new turn with the edited
   text and leaves the old run intact.

- [x] **Step 2: Run and verify**

`cargo test -p forge-module-assistant --test operator_http regenerate`
`pnpm -C apps/forge-admin/web test -- assistant-actions`
Expected: FAIL.

- [x] **Step 3: Implement**

- `load_last_user_message` on the store, ordered by `message_seq DESC LIMIT 1`.
- Regenerate builds a `TurnInput` with `history` from the conversation, the
  last user message as the current input, and `append_user: false`; add this
  flag to `TurnInput` (serde default false).
- Reject when `active_run_id` is Some; return `409`.
- UI: Stop button visible while streaming; Regenerate/Copy/Edit on assistant
  messages; Edit opens a composer prefilled with the user text.
- After every action, invalidate `conversation(id)` and `run(newId)`.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-module-assistant --test operator_http`
`pnpm -C apps/forge-admin/web test -- assistant-actions`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C5: Citations and tool activity timeline

**Files:** `forge-assistant/src/sources/docs.rs`,
`forge-agent/src/driver.rs`, `web/src/modules/ops/assistant/{ToolTimeline,CitationCard}.tsx`,
`page.tsx`, `types.ts`, tests.

**Interfaces:**
- Event payload `tool_result` gains
  `{ tool, status, summary, citations: Citation[] }`.
- `Citation { path, version, heading, char_offset, snippet }`.
- UI groups tool events by `tool_call_key`, shows arguments preview (redacted),
  decision, result summary, and citations.

- [x] **Step 1: Write failing tests**

1. A KB result with two citations emits both; UI renders two cards.
2. A failed tool shows `failed` and no citations.
3. A tool result without citations renders no empty card.
4. Raw `debug` fields are absent from the payload.

- [x] **Step 2: Run and verify**

`cargo test -p forge-assistant --test docs_source`
`pnpm -C apps/forge-admin/web test -- assistant-evidence`
Expected: FAIL.

- [x] **Step 3: Implement**

- Extend `DocHit` to `Citation`; the docs tool returns `citations` alongside
  text.
- Driver copies citations into the `tool_result` event payload; strips raw
  bodies/API keys.
- `ToolTimeline` renders ordered events; `CitationCard` links to
  `/admin/kb?path=...` (or the existing KB route).
- Add i18n keys; do not hard-code English.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-assistant --test docs_source`
`pnpm -C apps/forge-admin/web test -- assistant-evidence`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C6: Run metadata, tokens, latency, and cost

**Files:** `forge-module-assistant/src/http/operator.rs`,
`web/src/modules/ops/assistant/RunMeta.tsx`, `page.tsx`,
`web/tests/pages/assistant-run-meta.test.tsx`.

**Interfaces:**
- Consumes `GET /admin/assistant/runs/{id}` from C2.
- Produces `<RunMeta { status, usage, model, route, promptVersion, latencyMs,
  costMicros } />` under the transcript.
- Unknown values render `—`; no client-side estimation.

- [x] **Step 1: Write failing tests**

1. Tokens render from `usage`; model/route/prompt version render.
2. `cost_micros: null` renders `—`.
3. A running run shows `running` and no terminal latency.
4. The component does not fetch on every delta.

- [x] **Step 2: Run and verify**

`pnpm -C apps/forge-admin/web test -- assistant-run-meta`
Expected: FAIL.

- [x] **Step 3: Implement**

- Fetch with `useQuery(queryKeys.assistant.run(runId))`, `staleTime: 5_000`,
  disabled when no run id.
- Render a compact line: status · model · route · prompt v · tokens · latency ·
  cost.
- Invalidate once on `run_finished`/`run_cancelled`/`run_failed`, not per delta.

- [x] **Step 4: Run focused tests**

`pnpm -C apps/forge-admin/web test -- assistant-run-meta`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C7: Honest approval and reconnect states

**Files:** `web/src/modules/ops/assistant/page.tsx`,
`web/src/modules/ops/assistant/eventStream.ts`, tests.

**Interfaces:**
- Approval states: `pending | approved | denied | expired | stale`.
- A banner for `reconnecting`, `interrupted`, `failed`, `offline`.
- Missing `tool_call_key`: disable the action, show an error, refresh history.

- [x] **Step 1: Write failing tests**

1. `approval_required` without a key disables Approve and shows an error.
2. `approval_decided` with deny/expiry updates the panel, no spinner.
3. SSE failure switches to JSON polling and shows "reconnecting"; success hides
   it.
4. A gap (`seq > lastSeq + 1`) triggers a history refresh, not silent fill.

- [x] **Step 2: Run and verify**

`pnpm -C apps/forge-admin/web test -- assistant-approval`
Expected: FAIL.

- [x] **Step 3: Implement**

- Derive approval state from events + run status; do not keep a second source.
- On `approval_required`, require `tool_call_key`; otherwise
  `setPending(null)` + error + `refreshHistory()`.
- Reconnect banner keyed off the stream controller; hide on first event.
- For gaps, call `loadAssistantConversation` and reset `lastSeq` to the latest
  event, then resume.

- [x] **Step 4: Run focused tests**

`pnpm -C apps/forge-admin/web test -- assistant-approval`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C8: Sanitized markdown and complete UI states

**Files:** `web/src/modules/ops/assistant/MarkdownMessage.tsx`,
`page.tsx`, `web/package.json`, tests.

**Interfaces:**
- Produces `<MarkdownMessage text />` using `react-markdown` +
  `rehype-sanitize` with a fixed schema; no raw HTML.
- States: empty, loading skeleton, streaming, reconnecting, interrupted,
  failed, offline.

- [x] **Step 1: Write failing tests**

1. `**bold**` renders `<strong>`; a fenced code block renders `<code>`.
2. `<script>alert(1)</script>` renders as text; `javascript:` links are
   stripped.
3. Empty history shows the welcome state; a failed run shows an error with
   retry.
4. Offline shows a banner and disables send.

- [x] **Step 2: Run and verify**

`pnpm -C apps/forge-admin/web test -- assistant-markdown`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add `react-markdown` and `rehype-sanitize` to `web/package.json`; lockfile
  update is part of the task.
- Use a schema that allows headings/lists/code/links with `https`/relative
  hrefs only; no `dangerouslySetInnerHTML`.
- Replace the plain `<div>{b.text}</div>` for assistant messages.
- Add the state components; keep them in the page module, not `ui`.

- [x] **Step 4: Run focused tests**

`pnpm -C apps/forge-admin/web test -- assistant-markdown`
`pnpm -C apps/forge-admin/web run check:layers`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task C9: Feedback capture and eval export

**Files:** `forge-module-assistant/src/{http/operator,migrations}.rs`,
`web/src/modules/ops/assistant/page.tsx`, `web/src/core/http/admin-api.ts`,
`scripts/ai-eval/run-assistant-eval.mjs`, tests.

**Interfaces:**
- Table `assistant_feedback(run_id, conversation_id, actor_user_id, scope_key,
  rating SMALLINT, comment TEXT, created_at)`.
- `POST /admin/assistant/runs/{id}/feedback` `{ rating: 1|-1, comment? }`.
- Eval export includes feedback rows with the run's input/output summary.

- [x] **Step 1: Write failing tests**

1. Feedback is accepted once per run/actor; a second upserts.
2. Another actor cannot read or write it.
3. The eval export includes the rating and no raw prompt/secret.
4. UI thumbs send and show the saved state.

- [x] **Step 2: Run and verify**

`cargo test -p forge-module-assistant --test operator_http feedback`
`pnpm -C apps/forge-admin/web test -- assistant-feedback`
Expected: FAIL.

- [x] **Step 3: Implement**

- Migration fragment 11; unique `(run_id, actor_user_id)`.
- Handler validates `rating in {-1, 1}`, comment ≤ 1000 chars.
- UI thumbs up/down under the last assistant message; optimistic state, revert
  on error.
- Eval export joins feedback with conversation/run metadata; no prompt bodies.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-module-assistant --test operator_http`
`pnpm -C apps/forge-admin/web test -- assistant-feedback`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Checkpoints

- [x] **Checkpoint C1 (after C1–C2):**
  `cargo test -p forge-module-assistant --test agent_store --test operator_http`
  Review: scoping, tombstone, run summary.
- [x] **Checkpoint C2 (after C3–C4):**
  `pnpm -C apps/forge-admin/web test -- assistant`
  `pnpm -C apps/forge-admin/web run check:layers`
  Review: conversation rail, actions, no duplicate history.
- [x] **Checkpoint C3 (after C5–C7):**
  `pnpm -C apps/forge-admin/web test -- assistant`
  Review: citations, run meta, approval states.
- [x] **Checkpoint C4 (after C8–C9):**
  `pnpm -C apps/forge-admin/web test`
  `pnpm -C apps/forge-admin/web typecheck`
  `node scripts/check-admin-frontends.mjs`
  Review: sanitization, states, feedback.

## Deferred within Phase 2

These spec §5.10/§5.8 items are intentionally not in C1–C9; they now have tasks
in [`2026-12-11-ai-assistant-phase2b.md`](2026-12-11-ai-assistant-phase2b.md):

- conversation search (`q`) and profile panel;
- message-part reducer (`message_interrupted`/`message_restarted`);
- eval results visible to operators;
- store seams, LISTEN-driven streams, and the non-terminal partial unique
  index.

## Self-Review

- **Spec coverage:** §5.10 conversation management (C1/C3), actions (C4),
  evidence (C5), cost/latency (C6), approval states (C7), markdown/states (C8),
  feedback/eval (C9).
- **Placeholder scan:** every task has a failing test, exact files, and a
  command.
- **Type consistency:** `AssistantThreadSummary`, `TurnInput.append_user`,
  `Citation`, `AssistantRunSummary`, `assistant_feedback`.
- **Scope check:** nine tasks are large; if C4 regenerate needs a new state
  transition, split it into a Plan C2 before implementation.
