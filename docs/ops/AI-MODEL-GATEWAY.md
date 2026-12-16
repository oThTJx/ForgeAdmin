---
status: active
audience: operator
title: AI model gateway runbook
---

# AI model gateway runbook

Operational guide for `forge.module.ai` — the unified Forge-internal model
gateway. Product AI calls use `forge-module-ai-api::AiGateway` and a **RouteKey**.
Forge does not ship a public OpenAI-compatible proxy.

Design: [`ADR-026`](../ADR/026-ai-model-gateway.md). Operator overview:
[`AI-PLATFORM.md`](../AI-PLATFORM.md).

## Enablement

| Layer | Requirement |
|-------|-------------|
| Cargo | Feature `module-ai` (pulled in by `assistant`) |
| Profile | Module enabled in Bundle/Profile; slim `[ai]` section |
| Empty DB | Optional `bootstrap_seed = "default"` seeds connections/routes once |

```toml
[ai]
enabled = true
bootstrap_seed = "default"
```

Bootstrap applies **only** to an empty control plane. It never dual-reads old
policy JSON and never maps removed Purpose enums.

## Control plane

- Host boots `UnifiedModelGateway` (`wiring/ai_runtime.rs`) with PostgreSQL
  sinks/ledger and compiled protocol adapters. Admin HTTP and assistant/runs
  share one `SnapshotStore` + `CredentialPool`.
- Connections, credentials, deployments, routes, prompts, rate-limit and budget
  policies persist in `forge_ai_*` tables; Admin writes go through
  `ControlPlaneStore` first, then memory, then republish the live snapshot.
- Optional `bootstrap_seed` runs once after migrate when the plane is empty.
- Each Invocation stores the exact `control_plane_version`.
- In `FORGE_TENANT_MODE=multi`, connections / credentials / deployments /
  prompts / rate-limit policies are shared platform configuration: only `*` writes
  them. Tenant admins see them plus their own route/budget rows; overview, routes,
  budgets, invocations and usage filter to the session tenant (plus global rows
  where the surface is shared). Tenant ids are canonicalized (`validate_tenant_id`).
  In `single`, the same code path stamps the reserved `default` tenant.
- One **Deployment** = one **Operation** (chat, embedding, …), one endpoint, one
  capability set, one BillingScheme.
- Connection **Test** checks credential secret presence only in V1; live
  model-list / generation probes are explicitly incomplete (`ok: false`,
  `skipped: true`).

## RouteKey

Business callers select `namespace.purpose` keys such as
`assistant.operator.chat`. They never hard-code upstream model ids.

Admin UI: **AI → Budgets** owns first-class spend policies: platform, tenant or
route scope, UTC day/month window, hard/soft stop, multiple alert thresholds,
and the live status/alert view. A call is constrained by every matching policy.
**AI → Routes** (purposes) edits targets (ordered), requirements, prompt
binding, admission, and optionally binds a `budget_policy_id`; resolve preview
lives in a drawer on that page, not under the list.

## Parameter layering

Control-plane parameters (not end-user chat preferences):

```text
deployment default_params
  < route params ∪ target param_overrides
  < request CommonParams / provider_options
```

Empty / null means inherit. Admin configures the same shape on **Models**
(defaults) and **Routes** (overrides): temperature, top_p, seed, stop sequences,
max_output_tokens, chat thinking (`reasoning: { enabled, effort?, budget_tokens? }`),
plus an `extra` JSON object for provider extensions (reserved keys such as `model`,
`messages`, `temperature` and `max_tokens` are blocked). These controls are shown
only for text operations (chat / translation chat bridge); media/embedding/rerank
deployments use request-level inputs. Leave a field empty when the upstream model
rejects it (for example reasoning-only models). Adapters map thinking to upstream
fields (`reasoning_effort`, Anthropic `thinking`, Bailian `enable_thinking`).

Design: [`../superpowers/specs/2026-12-13-ai-param-defaults-overrides-design.md`](../superpowers/specs/2026-12-13-ai-param-defaults-overrides-design.md).

## Credentials and rate limits

1. Connection admission (RPM/TPM/concurrency) runs **before** credential
   selection.
2. Credential pool selects by priority/weight, skipping cool-downs.
3. Credential admission runs **after** selection.
4. Budget reservations are PostgreSQL-backed and shared across host instances:
   worst-case cost is held in every matching policy, settled to actual, and
   expired after 15 minutes. In-process rate limits are per-process only.

Rotate secrets in **Connections → Credential pool**. Secrets are vault-backed;
Admin HTTP never returns plaintext. Credential rows persist before the vault
write so a failed store upsert cannot leave an orphan secret; a failed vault
write compensates by deleting the new credential row.

## Prompts

- Draft → publish → immutable version.
- A prompt declares its template variables (`name`, `required`, optional `default`).
  The Admin editor derives them from `{{var}}` tokens, persists them with the prompt,
  and refuses to save/publish a template that uses an undeclared placeholder or an
  unclosed placeholder. Draft re-saves update the stored messages and content hash;
  published/archived versions are immutable.
- Invocation stores prompt key, version, and content hash.
- Missing required template variables fail before provider I/O.
- A route with a prompt binding compiles and **injects** the published
  prompt into chat requests before admission / provider I/O. The binding must name
  a prompt with a published version (or an explicit published version). Prompt
  binding is accepted on chat routes only; translation carries its own request-level
  prompt reference.

## Deployment and route authoring

- Deployment write validates: path-safe id, alias/model presence, a relative
  endpoint path, default parameters (temperature `0..=2`, top_p `0..=1`, positive
  max output, normalized reasoning, reserved `extra` keys), and a billing scheme
  that reports the units the operation settles (`tokens` for chat/embedding/rerank,
  `per_image` for image, `per_second` for STT/video/realtime, `per_character` for
  TTS/translation, or a compatible `hybrid`).
- Connection and deployment rows expose a `version`; Admin sends `If-Match` on
  update/delete and a stale value returns `409 version_conflict`.
- Route write validates targets (non-empty, unique, matching operation), prompt
  binding, admission/budget references, and bumps `version` server-side; Admin sends
  `If-Match` on edit and receives the new `ETag`.
- Operation is immutable on an existing deployment/route in Admin. A different
  model kind is a new deployment/purpose, never an in-place rewrite; Admin exposes
  this in the form instead of silently creating duplicate ids.
- Deleting a deployment/connection also removes its derived
  `deploy:{id}_rate` / `{connection}_rate` policy when no route binds it.
- Route requirements (tools, JSON schema, streaming, vision, min context,
  embedding dimensions, contract-first) are editable in Admin and drive eligibility
  exactly as `RouteResolver` evaluates them.

## Streaming / realtime / media (V1 honesty)

| Surface | API | V1 status |
|---------|-----|-----------|
| Request/response | `AiGateway::invoke` | Ready when conformance passes |
| Streaming | `AiGateway::stream` only (no second request flag) | Ready when adapter supports it |
| Realtime | `open_realtime(RealtimeInvocation)` | Contract first / Config only until live conformance |
| Async media | `poll_media` with tenant-bound handle | Contract first / Config only for video |

Do not treat Config-only / Contract-first Deployments as Ready in production
routing.

## Billing

Typed `BillingScheme`: tokens, per_image, per_second, per_character, hybrid.
Missing pricing or usage units fail closed (`AI_UNPRICED_OPERATION`). Deployment
writes reject a scheme that cannot report the operation's units.

A tenant-scoped call must match at least one active platform / tenant / route
budget policy; otherwise it fails with `AI_BUDGET_EXCEEDED` before provider I/O.
A bound policy that is missing or does not cover the tenant/route also fails closed.

## Observability and retention

- Assistant SLO series (`forge_assistant_*`) scrape with the host `/metrics`
  registry — see [`DASHBOARDS.md`](DASHBOARDS.md). Cost micros
  (`forge_assistant_cost_micros_total`) increment only when the invocation
  ledger returns a known amount; **unknown cost is excluded, never zero**.
- Invocation + ordered Attempts (credential id without secret, admission
  decision, `rate_delayed_ms`, redacted errors).
- `outcome_unknown` blocks unsafe replay.
- Usage Admin (`GET /admin/ai/usage`) uses a **hybrid** source: closed UTC days
  from `forge_ai_usage_daily`, today from invocation-level
  `forge_ai_invocation` totals (never sum Attempts). The response includes
  `source` (`mixed` | `daily_rollup` | `invocation`).
- Job `ai.usage_rollup` (cron `15 1 * * *` UTC when the Module + scheduler are
  enabled; `max_attempts(3)` + `retryable(true)`) idempotently upserts closed-day
  rows into `forge_ai_usage_daily`. Usage `group_by=provider` buckets by
  connection id (via deployment join). Closed-day queries fall back to
  invocation aggregates when the daily rollup table is empty.
- Provider presets are served from `GET /admin/ai/presets` (`PresetRegistry`
  builtins). OpenAI / custom OpenAI-compatible presets include media operation
  defaults. Video generation remains backend-capable (`OperationKind` + preset
  defaults + `poll_media` sink update) but is **not** offered in the Models form
  until media poll usage/cost settle is complete. `conformance=passed` Deployments
  (including preset-only/media) show Ready when routable.
- Route-bound rate-limit policy ids resolve against the live control-plane
  catalog at admission time; unbound routes use the process default policy.
  A bound policy id that is missing from the catalog is denied
  (`AI_INVALID_REQUEST`). Hard budgets remain PostgreSQL-backed via
  `PgBudgetLedger`.
- Admin mutations persist to `ControlPlaneStore` **before** updating the
  in-memory plane / republishing. Rate-limit policies still referenced by
  routes cannot be deleted.

## Conformance evidence

```powershell
node scripts/model-conformance/run.mjs --dry-run
node scripts/model-conformance/run.mjs --status
node scripts/model-eval/run.mjs --dry-run
node scripts/ai-eval/run-assistant-eval.mjs --fail-on-regression
cargo test -p forge-admin-server --features module-ai --test ai_strip_matrix --test ai_e2e
```

Live-provider checks are optional evidence; record unavailable providers
explicitly.

## Cutover

There is **no** compatibility path for Purpose, `forge_ai_policy` JSON, dual-read,
or alias shims. Feature-off builds strip Module routes, migrations, and UI.
