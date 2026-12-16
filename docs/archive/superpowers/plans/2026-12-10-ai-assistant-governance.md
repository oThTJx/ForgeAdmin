> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Plan B — AI Assistant Governed Capabilities

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` (if available) or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make every assistant action policy-checked: one retry/fallback
taxonomy, one conformance gate, one prompt pipeline, approval revalidation,
untrusted-data guardrails, tenant-safe knowledge, real egress/secret controls,
MCP parity, retention, and an eval gate.

**Architecture:** Keep the five planes from the design. Governance decisions
stay in `forge-model` and the AI Module control plane; execution checks stay in
`forge-agent`; knowledge stays in `forge-assistant::sources`. No new service,
no second gateway, no capability-specific business logic in the assistant.

**Tech Stack:** Rust 2021, Axum, SQLx/PostgreSQL, React 19, Vitest, GitHub
Actions.

**Spec:** `docs/superpowers/specs/2026-12-10-ai-assistant-hardening-design.md`

## Entry Criteria

Plan A's end-to-end scenario is green. If `run_timeout`/`tool_timeout` and
`tool_calls_used` are still missing from `AgentRunState`, land Plan A Task 9
first; this plan assumes durable limits and store-owned event sequences.

## Global Constraints

- One gateway (`UnifiedModelGateway`); no direct provider calls outside it.
- One control-plane snapshot; writes validate before publishing.
- Fail closed: unknown conformance, missing prompt, missing secret, tenant
  mismatch, stale approval, and untrusted data are explicit errors or
  delimited data — never silent fallback.
- Tenant comes from `AssistantAuthority`; never from model args or request
  bodies.
- Approval execution revalidates the live contract; frozen authority is not
  enough.
- Migrations are append-only fragments; no renumbering; no dual-read.
- Every behavior change starts with a failing test; run the focused crate test.
- Do not commit unless the user explicitly asks.

## Review Focus

- A provider returns 500 then the next deployment succeeds: exactly two
  attempts, one fallback reason, no duplicate cost.
- A `ContractFirst` deployment is not selectable for a production route; a
  governance route can opt in.
- A prompt with a required variable and no value fails before `invocations.start`.
- An approval taken under schema v1 is executed after v2 ships: it fails with
  `APPROVAL_STALE` and produces one tool result.
- A KB snippet around a Chinese term does not panic; tenant B never sees tenant
  A's document.
- A `.env`-style base URL is rejected at write time, not at first chat.

## Risks

| Risk | Mitigation |
|------|------------|
| Fallback retries duplicate side effects | Only `OutcomeUnknown` is terminal; `IdempotencySupport` decides retry; tests assert attempt count |
| Conformance gating blocks local fixtures | Allow `ContractFirst` only via an explicit route flag; fixture routes set it |
| Prompt injection changes request shape | Additive `ChatRequest.prompt_vars`; compiled items prepend; provider adapters untouched |
| Approval contract fields break old states | `serde(default)` fields; old approvals without hashes fail `APPROVAL_STALE` once |
| KB tenant column breaks existing rows | Backfill `tenant_id=''`; single-tenant reads keep working |
| Egress check breaks tests using loopback | `EgressPolicy { allow_private: true }` only in test constructors |
| MCP projection hides fields assistants need | Projection comes from the Admin resource spec, not an allow/deny list |

## File Map

| Area | Files |
|---|---|
| Retry | `crates/runtime/forge-model/src/retry.rs` (new), `gateway.rs`, `lib.rs`, `tests/fallback.rs` (new) |
| Conformance | `route.rs`, `snapshot.rs`, `gateway.rs`, `seed.rs`, `tests/route_resolution.rs` |
| Prompt | `prompt.rs`, `persistence.rs`, `snapshot.rs`, `gateway.rs`, `forge-module-ai/src/{store,admin_plane,seed}.rs`, `server/src/wiring/ai_runtime.rs`, `forge-module-ai-api/src/types.rs` |
| Approval | `forge-contracts/src/agent/run_state/approval.rs`, `mod.rs`, `forge-agent/src/{approval,driver}.rs`, tests |
| Guardrails | `forge-agent/src/guardrail.rs`, `driver.rs`, `forge-assistant/src/{turn,agent_model}.rs` |
| KB | `forge-assistant/src/sources/docs.rs`, `forge-module-assistant/src/migrations.rs`, `tests/kb.rs` |
| Secret/egress | `forge-module-ai/src/{admin_plane,store}.rs`, `forge-model/src/{credential,persistence}.rs`, `forge-model-providers/src/http.rs` |
| MCP | `crates/tools/forge-mcp/src/lib.rs`, `forge-admin-runtime/src/{tools,provider,resource}.rs`, tests |
| Retention/idempotency | `forge-assistant/src/{agent_store,pg_agent_store,turn}.rs`, `forge-module-assistant/src/{jobs,migrations}.rs` |
| Eval | `scripts/ai-eval/run-assistant-eval.mjs`, `scripts/agent-eval/run-agent-eval.mjs` (CI workflow lands in Plan D Task D5) |

---

## Task B1: One retry/fallback taxonomy for invoke and stream

**Files:** `crates/runtime/forge-model/src/retry.rs` (new), `gateway.rs`,
`lib.rs`, `crates/runtime/forge-model/tests/fallback.rs` (new).

**Interfaces:**
- Produces: `pub enum RetryClass { RetrySameKey, RetryNextDeployment,
  CooldownKey, OutcomeUnknown, Terminal }`.
- Produces: `pub fn classify_provider_error(code: &str) -> RetryClass`.
- Consumes: `error_codes`, `IdempotencySupport`.

- [x] **Step 1: Write the failing table test**

Create `tests/fallback.rs` with a scripted adapter returning:
`500` → `AI_PROVIDER_UNAVAILABLE`, `429` → `AI_RATE_LIMITED`,
`401` → `AI_PROVIDER_AUTH`, `403` → `AI_POLICY_DENIED`,
timeout after send → `AI_DEADLINE_EXCEEDED`, malformed body →
`AI_INVALID_PROVIDER_RESPONSE`. Assert `(code, class)` pairs.

- [x] **Step 2: Run it and verify it fails**

`cargo test -p forge-model --test fallback classify_table`
Expected: FAIL — module missing.

- [x] **Step 3: Implement the classifier and use it in both loops**

`retry.rs`:

```rust
pub enum RetryClass { RetrySameKey, RetryNextDeployment, CooldownKey, OutcomeUnknown, Terminal }

pub fn classify_provider_error(code: &str) -> RetryClass {
    match code {
        error_codes::AI_RATE_LIMITED => RetryClass::CooldownKey,
        error_codes::AI_PROVIDER_AUTH => RetryClass::RetrySameKey,
        error_codes::AI_POLICY_DENIED => RetryClass::Terminal,
        error_codes::AI_DEADLINE_EXCEEDED => RetryClass::OutcomeUnknown,
        error_codes::AI_PROVIDER_UNAVAILABLE
        | error_codes::AI_INVALID_PROVIDER_RESPONSE => RetryClass::RetryNextDeployment,
        _ => RetryClass::Terminal,
    }
}
```

- In `invoke_inner` and `stream_inner`, replace the ad-hoc
  `non_retryable/retryable_rate/auth_retry` block with one `RetryClass` match.
- `RetrySameKey`: exclude only the credential, keep the deployment.
- `RetryNextDeployment`: drop leases, continue to the next target.
- `CooldownKey`: cool the key for 60 s, exclude it, continue.
- `OutcomeUnknown`: do **not** retry; finish as `outcome_unknown`.
- `Terminal`: break; record `fallback_reason` and the final error.
- If `IdempotencySupport::Unsafe` and the error is a post-send timeout, force
  `OutcomeUnknown` regardless of the table.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-model --test fallback --test execute --test streaming`
Expected: PASS; a 500-then-200 fixture has two attempts and one invocation.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task B2: Conformance gate, realtime/media policy, param overrides

**Files:** `route.rs`, `snapshot.rs`, `gateway.rs`, `seed.rs`,
`tests/route_resolution.rs`, `tests/streaming.rs`.

**Interfaces:**
- Produces: `RouteRequirements.allow_contract_first: bool` (default false).
- Produces: `ResolvedTarget.param_overrides` applied to the adapter request.
- Consumes: `ConformanceState` from `ModelDeployment`.

- [x] **Step 1: Write failing resolver tests**

1. A route whose only deployment is `ConformanceState::ContractFirst` and
   `allow_contract_first=false` resolves with `NoEligible`.
2. The same route with `allow_contract_first=true` resolves.
3. A `VideoGeneration` route whose only deployment is `ContractFirst` (or
   `Unknown`/`Failed`) resolves with `NoEligible` even when
   `allow_contract_first=true` — media/realtime require `Passed`.
4. `param_overrides` on route/target merge in order: request < route < target.

- [x] **Step 2: Run and verify they fail**

`cargo test -p forge-model --test route_resolution conformance_gate`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add `allow_contract_first` to `RouteRequirements` with `#[serde(default)]`.
- In `RouteResolver::resolve`, after `deployment.enabled`, gate on the real
  enum (`Unknown | Passed | Failed | ContractFirst` — there is no `Ready` /
  `ConfigOnly`):
  - default: keep only `ConformanceState::Passed`
  - if `allow_contract_first`: also keep `ContractFirst`
  - always skip `Unknown` and `Failed`
- For `OperationKind::{ImageGeneration, VideoGeneration, SpeechToText,
  TextToSpeech, Realtime}`, require `Passed` unconditionally (ignore
  `allow_contract_first`); return
  `RouteResolveError::Ai(AiError::unsupported_operation(op))` when no
  `Passed` target exists.
- Pass `target.param_overrides` into `AdapterCall` as an additive
  `params: &ParameterOverrides` field; adapters apply request values first,
  then overrides, then deployment defaults.
- Seed: keep production routes strict; add a fixture route with
  `allow_contract_first: true` for local tests.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-model --test route_resolution --test streaming --test execute`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task B3: Prompt pipeline — PG-backed store and request injection

**Files:** `prompt.rs`, `persistence.rs`, `snapshot.rs`, `gateway.rs`,
`crates/modules/forge-module-ai/src/{store,admin_plane,seed}.rs`,
`apps/forge-admin/server/src/wiring/ai_runtime.rs`,
`crates/modules/forge-module-ai-api/src/types.rs`, `tests/prompt.rs`.

**Interfaces:**
- Produces: `ChatRequest.prompt_vars: BTreeMap<String, Value>` (serde default).
- Produces: `ControlPlaneStore::load_prompt_store() -> Result<PromptStore, AiError>`.
- Produces: `ModelGatewayBuilder::prompts(Arc<PromptStore>)`.
- Produces: `compile_prompt(store, binding, &vars, locale) -> Result<CompiledPrompt, AiError>`.
- Changes: `compile_prompt_snapshot` returns `Err` on missing prompt/variable.

- [x] **Step 1: Write failing tests**

1. A route bound to prompt `p1@v1` with `messages=[System("SYS")]` and request
   items `[user("hi")]` yields a provider request whose first item is `System`.
2. A required variable with no `prompt_vars` entry returns
   `AI_PROMPT_VARIABLE_MISSING` before `invocations.starts()` is non-empty.
3. A missing `p1` in the store returns `AI_PROMPT_NOT_FOUND` before any
   adapter call.
4. `prompt_vars` is not forwarded to the provider body.

- [x] **Step 2: Run and verify**

`cargo test -p forge-model --test prompt --test execute`
Expected: FAIL.

- [x] **Step 3: Implement**

- Extend `ChatRequest` with `prompt_vars` (`serde(default)`); adapters ignore it.
- `ControlPlaneStore::load_prompt_store()` reads `forge_ai_prompt` and
  `forge_ai_prompt_version`, calls `PromptStore::upsert_definition`,
  `put_draft`, and `publish` for the active version. Store it in
  `SharedPromptStore` (`Arc<RwLock<PromptStore>>`) so admin publish can swap.
- Wire `.prompts(Arc::clone(&prompt_store))` in `ai_runtime.rs`.
- In `compile_prompt_snapshot`, compile with `request.prompt_vars`; on success,
  replace `request.items` with `compiled.items` followed by the original
  non-system items; attach `output_schema` if present.
- Fail closed with `AI_PROMPT_NOT_FOUND` / `AI_PROMPT_VARIABLE_MISSING`; never
  return a snapshot with `content_hash: None` for a bound route.
- Admin `publish_prompt_version` refreshes the shared store after commit.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-model --test prompt --test execute`
`cargo test -p forge-module-ai --test admin_http --test plane`
Expected: PASS; a publish is visible to the next invocation.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task B4: Approval contract binding and TTL (expire-on-decide)

**Files:** `forge-contracts/src/agent/run_state/approval.rs`, `mod.rs`,
`forge-agent/src/{approval,driver}.rs`, `forge-assistant/src/{turn,audit}.rs`,
tests `forge-agent/tests/approvals.rs`, `forge-module-assistant/tests/agent_store.rs`.

**Interfaces:**
- Produces: `ApprovalEntry { tool_call_key, decision, reason,
  requested_at_unix, expires_at_unix, decided_by_user_id,
  schema_hash, policy_hash, arguments_hash, origin, decided_at_unix }`.
- Produces: `fn revalidate_approval(call, live_tool, principal) -> Result<(), ApprovalStale>`.
- TTL policy (shipped): **expire-on-decide** — `decide_approval` rejects
  `expires_at_unix <= now` with Conflict `"approval expired"`; no background
  approval sweeper / `list_expired_approvals` in P0 (pending entries stay
  Pending until a decide/resume path observes expiry).

- [x] **Step 1: Write failing tests**

1. Approve with schema v1, replace the tool with schema v2, drive: result is
   `ToolFailed { code: APPROVAL_STALE }` and the handler is not called.
2. Same schema, principal loses the tool permission: `APPROVAL_STALE`.
3. Same schema/arguments: handler runs once.
4. An approval past `expires_at_unix` is rejected on decide (Conflict
   `"approval expired"`); the tool handler is not called.

- [x] **Step 2: Run and verify**

`cargo test -p forge-agent --test approvals`
`cargo test -p forge-module-assistant --test agent_store`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add the four hash fields plus `origin`/`decided_at_unix` with serde defaults.
- `resolve_approval` stores the current call/tool fingerprints and arguments
  hash; `approve`/`reject` set `decided_at_unix`.
- Before `invoke` in `driver.rs`, call `revalidate_approval`; compare the live
  `ToolSchema.fingerprint`, principal `allowed_tools`, and canonical JSON hash
  of `call.arguments`. On mismatch, emit one `ToolFailed` and continue.
- Enforce TTL on the decide path (`expires_at_unix`); do **not** add a
  background approval sweeper in P0.
- Audit both the approval decision and the stale rejection.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-agent --test approvals`
`cargo test -p forge-module-assistant --test agent_store --test operator_http`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task B5: Guardrails and untrusted-data envelope

**Files:** `forge-agent/src/guardrail.rs`, `driver.rs`,
`forge-assistant/src/{turn,agent_model}.rs`, `forge-agent/tests/driver.rs`.

**Interfaces:**
- Produces: `GuardrailSet { input: Vec<Box<dyn Guardrail>>,
  output: Vec<Box<dyn Guardrail>>, tool: Vec<Box<dyn Guardrail>> }`.
- Produces: `wrap_untrusted(kind: &str, value: &Value) -> String`.
- Produces: `AssistantProfile.guardrails: GuardrailSet` (default empty).

- [x] **Step 1: Write failing tests**

1. Input containing a denied substring fails the run before the model call with
   `GUARDRAIL_INPUT_DENIED`.
2. Model output with a secret key is redacted before persistence.
3. A tool result containing a deny substring becomes an error tool result, not
   model instruction text.
4. KB/MCP results are wrapped as `UNTRUSTED(kind)` and the raw payload is not
   concatenated bare into the prompt.

- [x] **Step 2: Run and verify**

`cargo test -p forge-agent --test driver guardrail`
`cargo test -p forge-assistant --test turn guardrail`
Expected: FAIL.

- [x] **Step 3: Implement**

- Call `enforce(&set.input, &json!(user_input))` before `queue_model_call`.
- Call `enforce(&set.output, &json!(assistant_text))` after `ModelCompleted`;
  use the `redacted` value when present.
- Call `enforce(&set.tool, &tool_output)` before feeding a result.
- Add `wrap_untrusted`: JSON-encode the value, strip control chars, and prefix
  `"[UNTRUSTED {kind}] … [/UNTRUSTED]"`; all KB/MCP/tool content goes through it.
- Replace `DenySubstring`'s lower/upper-case sensitivity with a documented
  normalization; reject empty needles at configuration time.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-agent --test driver`
`cargo test -p forge-assistant --test turn --test docs_source`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task B6: KB tenant isolation, char-safe snippets, citations

**Files:** `forge-assistant/src/sources/docs.rs`,
`forge-module-assistant/src/migrations.rs`, `tests/kb.rs`,
`tests/pg_docs_source.rs`.

**Interfaces:**
- Schema: `forge_kb_docs(tenant_id TEXT NOT NULL DEFAULT '', path TEXT, …,
  PRIMARY KEY (tenant_id, path))`.
- Produces: `DocHit { path, version, heading, char_offset, snippet, audience }`.
- Produces: `snippet_for` using `char_indices` boundaries.
- Produces: locale-aware FTS config (`simple` for CJK, `english` otherwise).

- [x] **Step 1: Write failing tests**

1. Index a Chinese document; search the Chinese term; snippet is valid UTF-8
   and does not panic at a boundary.
2. Tenant A never sees tenant B's document; customer never sees operator docs.
3. `docs.search` with an empty query returns `AI_INVALID_REQUEST`, not all docs.
4. A 33k-char hit is trimmed to the retrieval budget.

- [x] **Step 2: Run and verify**

`cargo test -p forge-assistant --test kb --test docs_source --test pg_docs_source`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add `tenant_id` to the schema and migration fragment 8; backfill `''`.
- Every query filters `tenant_id = $tenant` plus audience.
- Rewrite `snippet_for` with `char_indices`; select a window around the first
  match, clamp to char boundaries, never slice bytes.
- Add `heading` (first markdown heading before the hit) and `char_offset`.
- Add `tsv` generation using `simple` when the body contains CJK; migration
  reindexes the table.
- Retrieval budget: max 8 hits / 8k chars; reject empty query.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-assistant --test kb --test docs_source --test pg_docs_source`
`cargo test -p forge-module-assistant --test kb --test migrations`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task B7: Secret lifecycle and egress at write time

**Files:** `forge-module-ai/src/{admin_plane,store}.rs`,
`forge-model/src/{credential,persistence}.rs`,
`forge-model-providers/src/http.rs`, tests `forge-module-ai/tests/admin_http.rs`,
`forge-model-providers/tests/harness.rs`.

**Interfaces:**
- Produces: `AdminPlane::upsert_connection` calls
  `GuardedHttpClient::validate_base_url` before persistence.
- Produces: `CredentialStore::delete_secret(secret_ref)`.
- Produces: resolved-IP pinning via a custom reqwest resolver in
  `GuardedHttpClient::new`.

- [x] **Step 1: Write failing tests**

1. `upsert_connection` with `http://127.0.0.1:8080` returns
   `AI_INVALID_REQUEST` and persists nothing.
2. `http://localtest.me`, `http://0x7f000001`, and an IPv6-mapped loopback are
   rejected.
3. A host that resolves to a private IP after DNS is rejected at connect time.
4. Deleting a credential removes the vault secret; recreating the same id does
   not resurrect the old secret.

- [x] **Step 2: Run and verify**

`cargo test -p forge-module-ai --test admin_http`
`cargo test -p forge-model-providers --test harness`
Expected: FAIL.

- [x] **Step 3: Implement**

- Call `validate_base_url` in `upsert_connection` (and `replace_state`),
  before the snapshot publish.
- Parse IP literals with `std::net::IpAddr` (no prefix blacklist); reject
  loopback, private, link-local, multicast, unspecified, and IPv4-mapped
  loopback.
- Install a `reqwest::dns::Resolve` wrapper that resolves once, rejects any
  private/loopback address, and pins the resolved addresses for the request.
- On `delete_credential`, remove `secret_ref` from the vault first; abort if
  the vault delete fails.
- `secret_ref` is generated server-side (`cred_<uuid>`), not taken from input.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-module-ai --test admin_http --test plane`
`cargo test -p forge-model-providers --test harness`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task B8: MCP schema parity and field projection

**Files:** `crates/tools/forge-mcp/src/lib.rs`,
`crates/runtime/forge-admin-runtime/src/{tools,provider,resource}.rs`,
`crates/tools/forge-mcp/tests/stdio.rs`,
`crates/runtime/forge-admin-runtime/tests/tools.rs`.

**Interfaces:**
- Produces: `ListQuery { q, page, page_size, filters }` honored by
  `admin.query_records`.
- Produces: `project_record(resource, record, principal) -> Value` using the
  Admin resource field spec; hidden fields are omitted.
- Produces: `tools/list` schema exactly matching accepted arguments.

- [x] **Step 1: Write failing tests**

1. `admin.query_records` with `page=2&page_size=5` returns 5 items and the
   correct `total`; `q` filters; unknown fields are ignored or rejected per
   schema.
2. A hidden Admin field is absent from `admin.get_record` output.
3. `tools/list` for `admin.query_records` declares exactly the accepted
   properties and required fields.
4. A tenant-B user receives no tenant-A records.

- [x] **Step 2: Run and verify**

`cargo test -p forge-mcp --test stdio`
`cargo test -p forge-admin-runtime --test tools`
Expected: FAIL.

- [x] **Step 3: Implement**

- Build the query from `q/page/page_size/filters`; cap `page_size` at 100.
- Reuse the Admin resource projection for both list and get; never serialize
  `record.data` raw.
- Generate `tools/list` from the same argument struct used by the handler (one
  source of truth), including `required`.
- Resolve tenant from the authenticated actor, not from arguments.
- Audit allow/deny/error with the same shape as HTTP.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-mcp --test stdio`
`cargo test -p forge-admin-runtime --test tools`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task B9: Retention scheduler and idempotent turn accept

**Files:** `forge-assistant/src/{agent_store,pg_agent_store,turn}.rs`,
`forge-module-assistant/src/{jobs,migrations,lib}.rs`,
`tests/agent_store.rs`, `tests/turn.rs`.

**Interfaces:**
- Produces: `AssistantAgentStore::list_due_terminal(cutoff, limit) -> Vec<AssistantResolvedRun>`.
- Produces: `AssistantTurnService::accept_turn` dedupes on
  `(scope, actor, conversation, client_turn_id)` returning the original run.
- Produces: `assistant_turn_dedupe` table + migration fragment 9.

- [x] **Step 1: Write failing tests**

1. Two `accept_turn` calls with the same `client_turn_id` return the same
   `run_id` and create one run.
2. A terminal run older than the retention cutoff is tombstoned; messages and
   events are gone, the tombstone remains.
3. Restoring a backup does not resurrect a tombstoned run.
4. The job handler runs the sweep and reports counts.

- [x] **Step 2: Run and verify**

`cargo test -p forge-assistant --test agent_store --test turn`
`cargo test -p forge-module-assistant --test operator_http`
Expected: FAIL.

- [x] **Step 3: Implement**

- Add `client_turn_id: Option<String>` to `TurnInput`; in the same transaction
  as `create_run`, insert `assistant_turn_dedupe(scope, actor, conversation,
  client_turn_id, run_id)` with `ON CONFLICT DO NOTHING`; on conflict return
  the existing run.
- `list_due_terminal` selects terminal runs with `updated_at < cutoff` and no
  tombstone.
- `jobs.rs` contributes a `JobHandler` that calls `retain_terminal` and logs
  counts; register it in the assistant Module contributions.
- Restore path checks tombstones before re-inserting history.

- [x] **Step 4: Run focused tests**

`cargo test -p forge-assistant --test agent_store --test turn`
`cargo test -p forge-module-assistant --test operator_http --test migrations`
Expected: PASS.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Task B10: Eval fixtures and local regression runner

**Files:** `scripts/ai-eval/run-assistant-eval.mjs`,
`scripts/agent-eval/run-agent-eval.mjs`, `docs/TESTING.md`,
`docs/ops/AI-MODEL-GATEWAY.md`.

**Interfaces:**
- Produces: eval fixtures under `scripts/ai-eval/fixtures/` with
  `{ name, input, expected }`.
- Produces: a `--fail-on-regression` flag and a nonzero exit on any critical
  case.
- Does **not** own CI workflow wiring — that lands in Plan D Task D5
  (`.github/workflows/ai-gates.yml`).

- [x] **Step 1: Add a deliberately broken fixture**

Add `critical-refund` with an expected approval and a wrong-tool fixture; the
runner must exit nonzero when the route/tool changes.

- [x] **Step 2: Run and verify**

`node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression`
Expected: FAIL (broken fixture) before the runner honors the flag.

- [x] **Step 3: Implement**

- Make the runner load fixtures, execute the in-memory assistant, and compare
  structured outcomes (tool name, approval, terminal kind, citation path).
- Add `--fail-on-regression`; print a JSON summary.
- Update `docs/TESTING.md` with the local command and note that the release
  CI gate is Plan D Task D5.

- [x] **Step 4: Run focused checks**

`node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression`
Expected: PASS with the fixed fixture; FAIL with the broken fixture.

- [ ] **Step 5: Commit (only if the user asked for commits)**

---

## Contract Additions (2026-12-11)

These were added after the original ten tasks and are now part of the merged
baseline.

### B11 — Admin HTTP version contract

- `PUT /admin/ai/routes/{key}` accepts `If-Match` (`"<version>"` or `*`),
  rejects stale versions with `409 version_conflict`, and returns `ETag`.
- Rate-limit optimistic conflicts use `AI_VERSION_CONFLICT` and map to `409`.
- Covered by `crates/modules/forge-module-ai/tests/admin_http.rs`
  (`route_put_requires_matching_if_match_and_returns_etag`) and the
  `if_match_*` unit tests.
- `POST /admin/ai/connections/{id}/test` no longer claims
  `authentication.ok` from secret presence (spec §5.7). It returns
  `authentication: { ok: null, skipped: true, … }`, runs egress
  `validate_base_url` as `egress.ok`, and keeps `model_list` /
  `generation` skipped until a bounded live provider probe exists.

### B12 — Server SSE contract

- `id: <seq>`, `Last-Event-ID`/`?after=` equivalence, `gap`, `ping`, and
  `error {code: stream_timeout}` are implemented in
  `forge-module-assistant/src/http/operator.rs`.
- `ApprovalRequired` is no longer treated as terminal; the stream stays open
  until a real terminal event or error.
- Covered by the `approval_required_is_not_a_terminal_sse_frame` and
  `idle_sse_emits_ping_then_stream_timeout` unit tests.

## Checkpoints

- [x] **Checkpoint 1 (after B1–B3):**
  `cargo test -p forge-model --test fallback --test route_resolution --test prompt --test execute`
  Review: one classifier, conformance gate, prompt injection.
- [x] **Checkpoint 2 (after B4–B6):**
  `cargo test -p forge-agent --test approvals --test driver`
  `cargo test -p forge-assistant --test kb --test docs_source --test turn`
  Review: stale approval, guardrails, tenant-safe KB.
- [x] **Checkpoint 3 (after B7–B9):**
  `cargo test -p forge-module-ai --test admin_http --test plane`
  `cargo test -p forge-mcp --test stdio`
  Review: SSRF/secret, MCP parity, retention/idempotency.
- [x] **Checkpoint 4 (B10):**
  `node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression`
  `powershell -File scripts/check-standards.ps1`
  `powershell -File scripts/check-dep-edges.ps1`
  Note: CI workflow + series gate remain Plan D Task D5.

## Self-Review

- **Spec coverage:** B1/B2 close retry/conformance; B3 prompt; B4 TOCTOU; B5
  guardrails; B6 KB; B7 secret/egress; B8 MCP; B9 retention/idempotency; B10
  local eval runner (CI in D5).
- **Placeholder scan:** no "handle errors" steps; each task has a failing test,
  files, and a command.
- **Type consistency:** `RetryClass`, `allow_contract_first`,
  `ChatRequest.prompt_vars`, `ApprovalEntry` hashes, `GuardrailSet`,
  `DocHit`, `client_turn_id`. Conformance uses `Passed` (not `Ready`).
- **Scope check:** this is one governance phase; if B7 grows (DNS pinning and
  vault lifecycle), execute write-time URL validation → vault delete → DNS pin
  as three sequential steps rather than one mega-diff.
