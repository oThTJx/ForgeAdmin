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

- Connections, credentials, deployments, routes, prompts, rate-limit and budget
  policies live in `forge_ai_*` tables owned by the Module.
- Snapshots publish atomically; each Invocation stores the exact
  `control_plane_version`.
- One **Deployment** = one **Operation** (chat, embedding, …), one endpoint, one
  capability set, one BillingScheme.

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
Admin HTTP never returns plaintext.

## Prompts

- Draft → publish → immutable version.
- Invocation stores prompt key, version, and content hash.
- Missing required template variables fail before provider I/O.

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

- Invocation + ordered Attempts (credential id without secret, admission
  decision, `rate_delayed_ms`, redacted errors).
- `outcome_unknown` blocks unsafe replay.
- Usage aggregates by route / model / provider / day from **invocation-level**
  totals (do not double-count Attempts).

## Conformance evidence

```powershell
node scripts/model-conformance/run.mjs --dry-run
node scripts/model-conformance/run.mjs --status
node scripts/model-eval/run.mjs --dry-run
cargo test -p forge-admin-server --features module-ai --test ai_strip_matrix --test ai_e2e
```

Live-provider checks are optional evidence; record unavailable providers
explicitly.

## Cutover

There is **no** compatibility path for Purpose, `forge_ai_policy` JSON, dual-read,
or alias shims. Feature-off builds strip Module routes, migrations, and UI.
