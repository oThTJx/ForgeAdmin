---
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
- One **Deployment** = one **Operation** (chat, embedding, …), one endpoint, one
  capability set, one BillingScheme.
- Connection **Test** checks credential secret presence only in V1; live
  model-list / generation probes are explicitly incomplete (`ok: false`,
  `skipped: true`).

## RouteKey

Business callers select `owner.scenario` keys such as
`assistant.operator.chat`. They never hard-code upstream model ids.

Admin UI: **AI → Routes** edits targets (ordered), requirements, prompt binding,
admission, and budget policy without a separate budgets page.

## Credentials and rate limits

1. Connection admission (RPM/TPM/concurrency) runs **before** credential
   selection.
2. Credential pool selects by priority/weight, skipping cool-downs.
3. Credential admission runs **after** selection.
4. Hard budgets are PostgreSQL-backed and shared across host instances.
   In-process limits are per-process only.

Rotate secrets in **Connections → Credential pool**. Secrets are vault-backed;
Admin HTTP never returns plaintext. Credential rows persist before the vault
write so a failed store upsert cannot leave an orphan secret; a failed vault
write compensates by deleting the new credential row.

## Prompts

- Draft → publish → immutable version.
- Invocation stores prompt key, version, and content hash.
- Missing required template variables fail before provider I/O.
- A route with a prompt binding compiles and **injects** the published
  prompt into chat requests before admission / provider I/O. Non-chat
  requests with a binding fail closed (`AI_PROMPT_VALIDATION_FAILED`).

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
Missing pricing or usage units fail closed (`AI_UNPRICED_OPERATION`).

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
