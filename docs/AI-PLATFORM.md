---
status: active
audience: operator
title: Forge AI platform guide
---

# AI platform guide

Forge treats AI as an optional product surface over the same Module,
Contribution, Capability, authorization, audit, and job boundaries as the rest
of the platform. It is not a second application runtime.

This guide covers runtime configuration and operations. To contribute code as an
AI agent or with AI assistance, read [`AI-COLLABORATION.md`](AI-COLLABORATION.md).

## Contents

- [Surfaces and feature gates](#surfaces-and-feature-gates)
- [Model gateway](#model-gateway)
- [Operator assistant](#operator-assistant)
- [Customer assistant](#customer-assistant)
- [Knowledge base](#knowledge-base)
- [HTTP MCP](#http-mcp)
- [Durable agent runs](#durable-agent-runs)
- [Capability and approval model](#capability-and-approval-model)
- [Evaluation and release evidence](#evaluation-and-release-evidence)
- [Operational safety](#operational-safety)

## Surfaces and feature gates

AI-related behavior is opt-in at compile time:

| Feature | Enables | Requires at runtime |
|---------|---------|---------------------|
| `module-ai` | Unified AI Module (control plane, Admin HTTP, migrations) | Module enabled + slim `[ai]` |
| `module-assistant` | First-class `forge.module.assistant` (chat + KB; implies `module-ai`) | Enable Module via `assistant` Bundle / `profile.assistant.toml` + `[assistant.*]` |
| `mcp-http` | Read-only MCP endpoint at `POST /mcp` | An authenticated session |
| `agent-run` | Durable run store, run trigger, review endpoint | `[agent.runs]` |
| `module-case-analysis` | Optional **Proof** case-analysis run tracer (not product CCC) | `agent-run`; enable `forge.module.case_analysis` in the profile (profile-local row, no Bundle) + `[agent.runs]` |
| `otel` | OTLP tracing export | `FORGE_OTLP_ENDPOINT`; use `forge_obs` helpers for explicit cross-service trace propagation |

Example builds:

```powershell
cargo run -p forge-admin-server --features module-ai
cargo run -p forge-admin-server --features module-assistant -- `
  --profile apps/forge-admin/profile.assistant.toml
cargo run -p forge-admin-server --features mcp-http
cargo run -p forge-admin-server --features agent-run
cargo run -p forge-admin-server --features agent-run,module-case-analysis
```

AI Admin (connections, models, routes, prompts) is contributed by
`forge.module.ai` when `module-ai` is compiled and the Module is enabled —
assistant chat is not required to prepare the control plane. Operator /
customer chat and KB HTTP are contributed by `forge.module.assistant` only
when that Module is Profile-enabled (descriptor depends on AI +
`ai.model_gateway`).

## Model gateway

All product AI I/O goes through `forge-module-ai-api::AiGateway`:

| Method | Use |
|--------|-----|
| `invoke` | Request/response (chat, embedding, …) |
| `stream` | Streaming completions (sole streaming entry) |
| `open_realtime` | Realtime sessions via `RealtimeInvocation` |
| `poll_media` | Async media jobs with tenant-bound handles |

Callers select a **RouteKey** (`namespace.purpose`, e.g. `assistant.operator.chat`).
They must not hard-code upstream model names. One Model Deployment stores
exactly one Operation, endpoint, capability set, and BillingScheme.
Deployment `default_params` and route `params` layer as
request > route/target > deployment (see
[`ops/AI-MODEL-GATEWAY.md`](ops/AI-MODEL-GATEWAY.md#parameter-layering)).

Provider Presets are data (base URL, auth, rate-limit header maps). Protocol
differences are compile-time Adapters (`openai_chat`, `openai_responses`,
`anthropic_messages`, embeddings, media, realtime, …).

Checked-in Profile TOML is intentionally slim:

```toml
[ai]
enabled = true
bootstrap_seed = "default"
```

Connections, credentials, deployments, routes, and prompts are control-plane
records (Admin UI or bootstrap seed on an empty DB). See
[`ops/AI-MODEL-GATEWAY.md`](ops/AI-MODEL-GATEWAY.md) and
[`ADR-026`](ADR/026-ai-model-gateway.md).

### Provider credentials

Credentials are vault-backed via the AI Connections credential pool
(`platform.secrets` / `SecretStore`). Multiple credentials may share one
connection with priority, weight, and cooldown. Connection admission runs before
key selection; credential admission runs after.

Never put raw provider keys in Profile TOML, source control, logs, or issue
reports.

### Admin AI HTTP

Session-authenticated routes under `/admin/ai/*` (Module Contributions), including:

| Method and path | Role |
|-----------------|------|
| `GET /admin/ai/overview` | Control-plane counts / version, effective RouteKey summary, optional usage pulse |
| `GET/PUT /admin/ai/connections` | Provider connections |
| `…/connections/{id}/credentials` | Credential pool (no secret readout) |
| `GET/PUT /admin/ai/models` | Deployments (one Operation each) |
| `GET/PUT /admin/ai/routes` | RouteKey definitions + resolve preview |
| `GET/POST /admin/ai/prompts` + publish | Versioned prompts |
| `GET/PUT /admin/ai/rate-limit-policies` | Explicit rate-limit CRUD |
| `GET/PUT /admin/ai/budget-policies` | Budget policies (scope, window, hard/soft stop, thresholds) |
| `GET /admin/ai/budget-status` / `budget-alerts` | Window pressure, projection, and threshold events |
| `GET /admin/ai/invocations` / `usage` | Ledger and aggregates |

There is no legacy `/admin/ai/policy` JSON surface.

### Budgets

Budget governance is a standalone runtime capability (`forge-budget`) shared by
the gateway and Admin. A call is constrained by **every active policy** whose
scope contains it: route-scoped, then tenant-scoped, then platform-wide. All
matching policies must admit the reservation; the narrowest is evaluated first
and any denial releases holds already taken.

- A policy has a UTC `day` or `month` window, a ceiling in micros, a hard/soft
  stop, ascending alert thresholds in basis points, and active/disabled state.
  Scope is `(tenant_id?, route?)`; `(tenant, route, window)` and `name` are unique.
- Before the provider call the gateway reserves the worst-case estimated cost in
  every matching policy. Hard-stop policies deny when
  `spent + reserved + estimate > limit`; soft-stop policies always reserve.
- After the call the reservation settles to actual cost; zero-cost or failed
  calls release it. Reservations expire after 15 minutes so a crashed process
  cannot hold budget.
- Threshold events are persisted once per `(policy, window, threshold)` and
  surfaced through `budget-alerts`; they never block traffic.
- `budget-status` reports window bounds, spent, reserved, remaining, used bps,
  burn rate, end-of-window projection and crossed thresholds.

## Operator assistant

Interactive chat uses the durable `forge-agent` driver (not `forge-run`). Model
I/O goes through `AiGateway` with RouteKey `assistant.operator.chat`. State
changes are pure `AgentTransition` reducers; the driver only executes
`CallModel` / `ExecuteTool` effects under a lease.

Session-authenticated turn routes:

```text
POST /admin/assistant/conversations/{conversation_id}/turns
GET  /admin/assistant/conversations/{conversation_id}
GET  /admin/assistant/runs/{run_id}/events?after={seq}
POST /admin/assistant/runs/{run_id}/approval
POST /admin/assistant/runs/{run_id}/cancel
POST /admin/assistant/runs/{run_id}/reconcile   (operator)
POST /admin/assistant/runs/{run_id}/abandon     (operator)
```

Start-turn body:

```json
{
  "message": "Show me the latest failed jobs",
  "context": {
    "route": "/admin/jobs",
    "resource_id": null,
    "record_id": null,
    "filters": {},
    "selection": null
  }
}
```

Response: `{ "conversation_id", "run_id", "status" }`. Conflicts return HTTP
`409` with `{ "code": "run_active" }` or `{ "code": "run_waiting_approval" }`.

Conversation ids are scoped to the authenticated user + tenant. Page context is
quoted model data only and never grants access. Mutating tools pause for
approval; the approval handler commits the decision and emits
`NOTIFY assistant_run_wake` — it never executes tools. The host
`LISTEN`s that channel (plus a periodic lease/effect recovery poll) and resumes
under a lease. Destructive tools require independent review when configured;
self-approval fails closed.

There is no compatibility alias for `/admin/assistant/chat`.

Reconnect uses `GET …/runs/{run_id}/events?after={seq}` (database watermark /
gap-fill). Prefer `Accept: text/event-stream` for SSE; `application/json`
returns a one-shot page for clients that still poll. Cancel is durable and
wakes the lease owner across instances via `NOTIFY` / LISTEN (recovery poll
covers lost notifications).
`OutcomeUnknown` requires operator `reconcile` or `abandon` — never treat as a
successful cancel. Tenant comes from trusted session scope (`TenantScope`),
never from model arguments or raw SQL filters.

Retention deletes thread messages, run events, tool-result payloads, executable
effects, attempts and control rows, then writes a content-free
`assistant_run_tombstone` while preserving the trusted tenant scope. Backup
restore must reapply the deletion set before history becomes queryable. Operator
dashboards should track runs, turns, approvals, denials, unknown outcomes,
TTFT/duration, and token/cost (some counters may ride existing metrics seams).

Operator runs use the selected Admin tenant context (`tenant_context`) for
platform operators (`*`), otherwise the actor's own `tenant` attr.

The operator profile controls instructions, allowed tools/sources, escalation,
and optional skills. Tools are projected from the Capability catalog with
strict schema documents (description required); authorization still comes from
the acting principal.

## Customer assistant

Customer-facing routes (signed bearer session, not Admin cookie):

```text
POST /assistant/conversations/{conversation_id}/turns
GET  /assistant/conversations/{conversation_id}
POST /assistant/runs/{run_id}/approval
POST /assistant/runs/{run_id}/cancel
POST /assistant/escalate
```

Set `FORGE_CUSTOMER_SESSION_SECRET` to at least 32 bytes before enabling this
path. Reconcile/abandon remain operator-only.

The HMAC session claims carry `sub`, `aud`, `exp`, and an optional canonical
`tenant`. Multi-tenant deployments must include `tenant`; it is validated and
becomes the run/conversation/artifact scope. An absent claim uses the
single-tenant bucket, so do not run multi-tenant C-end assistant traffic without it.

The customer profile should be narrower than the operator profile:

- public/customer document audience only
- no operator SOPs
- no account-data tools unless a customer-scoped source is explicitly bound
- escalation to a support queue instead of broad write access

## Knowledge base

Run:

```powershell
node scripts/kb/index-docs.mjs
```

The Docker API build runs this indexer automatically and copies the generated
index into the runtime image. Rebuild the API image after documentation content
or audience front matter changes.

The indexer scans `docs/` except `archive/` and includes only Markdown files with
front matter:

```markdown
---
audience: public
title: Customer FAQ
---
```

Allowed audiences are `public`, `customer`, and `operator`. Audience filtering is
part of retrieval and must prevent customer searches from returning operator-only
content.

The product host uses PostgreSQL full-text search and returns citations. It does
not embed a separate vector database or search cluster. See
[`ops/SEARCH.md`](ops/SEARCH.md).

## HTTP MCP

Build with `--features mcp-http` to expose:

```text
POST /mcp
GET  /admin/mcp/tools
GET  /admin/mcp/audit
```

The endpoint:

- requires an authenticated Admin session
- checks Origin
- applies a per-session rate limit
- projects the live Admin runtime and audit sink
- preserves the acting principal's permissions
- exposes read-only Admin meta tools in the current compatibility surface

Capability-id tools are introduced through the shared projection layer. New
business tools must reference registered Capability bindings and must not bypass
authorization, approval, idempotency, or audit.

## Durable agent runs

Enable runs with:

```toml
[agent.runs]
enabled = true
permission = "runs.create"
```

and build with `--features agent-run`.

Routes:

| Method and path | Purpose |
|-----------------|---------|
| `POST /admin/runs` | Start a supported durable run kind |
| `POST /admin/runs/{id}/review` | Approve or reject a suspended review step |

Only run kinds contributed by enabled Modules are accepted. The host fails
closed for unknown kinds. Run state, dedupe, steps, approvals, tool ledger, and
artifacts are durable; retries use idempotency keys derived from the run and
step.

For retention and backup, see [`ops/BACKUP.md`](ops/BACKUP.md).

## Capability and approval model

The AI surfaces do not define a parallel tool schema. They consume the same
Capability metadata contributed by Modules:

```text
Module
  └─ CapabilityContribution
       └─ CapabilityBinding (descriptor + invoker)
            ├─ HTTP / Admin projection
            └─ Agent Tool projection
```

The descriptor carries effect, permissions, idempotency, audit, and approval
requirements. A denial happens before the side effect. Tool names are stable
Capability ids unless an older compatibility meta-tool is explicitly documented.

## Evaluation and release evidence

Deterministic checks:

```powershell
node scripts/model-eval/run.mjs --dry-run
node scripts/ai-eval/run-assistant-eval.mjs --dry-run
node scripts/agent-eval/run-agent-eval.mjs --dry-run
```

For changes to a model, prompt, skill, tool allowlist, or purpose route, include:

- the affected purpose and model chain
- denial and approval behavior
- side-effect count
- citation/audience checks for KB answers
- cost and latency evidence when available
- reset/rollback instructions

## Operational safety

- Grant the smallest tool and data scope that satisfies the use case.
- Keep customer and operator knowledge audiences separate.
- Treat retrieved documents and tool output as untrusted input.
- Keep provider keys in the vault or a secret manager.
- Redact prompts, tool args, and outputs before exporting traces.
- Apply per-run token and cost limits.
- Preserve confirmation for mutating/destructive actions.
- Monitor denied tool calls and run failures without logging secrets.
- Use durable runs, not long-lived HTTP requests, for multi-step background work.
