---
audience: operator
title: Forge AI platform guide
---

# AI platform guide

Forge treats AI as an optional product surface over the same Module,
Contribution, Capability, authorization, audit, and job boundaries as the rest
of the platform. It is not a second application runtime.

This guide covers runtime configuration and operations. To contribute code as an
AI agent or with AI assistance, read [`AI-COLLABORATION.md`](AI-COLLABORATION.md).

## Surfaces and feature gates

AI-related behavior is opt-in at compile time:

| Feature | Enables | Requires at runtime |
|---------|---------|---------------------|
| `module-ai` | Unified AI Module (control plane, Admin HTTP, migrations) | Module enabled + slim `[ai]` |
| `assistant` / `module-assistant` | First-class `forge.module.assistant` (chat + KB; implies `module-ai`) | Enable Module via `assistant` Bundle / `profile.assistant.toml` + `[assistant.*]` |
| `mcp-http` | Read-only MCP endpoint at `POST /mcp` | An authenticated session |
| `agent-run` | Durable run store, run trigger, review endpoint | `[agent.runs]` |
| `module-case-analysis` | Optional **Proof** case-analysis run tracer (not product CCC) | `agent-run`, case-analysis Bundle/Profile, `[agent.runs]` |
| `otel` | OTLP tracing export and W3C propagation | `FORGE_OTLP_ENDPOINT` for export |

Example builds:

```powershell
cargo run -p forge-admin-server --features module-ai
cargo run -p forge-admin-server --features assistant -- `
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

Callers select a **RouteKey** (`owner.scenario`, e.g. `assistant.operator.chat`).
They must not hard-code upstream model names. One Model Deployment stores
exactly one Operation, endpoint, capability set, and BillingScheme.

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
| `GET /admin/ai/overview` | Control-plane counts / version |
| `GET/PUT /admin/ai/connections` | Provider connections |
| `…/connections/{id}/credentials` | Credential pool (no secret readout) |
| `GET/PUT /admin/ai/models` | Deployments (one Operation each) |
| `GET/PUT /admin/ai/routes` | RouteKey definitions + resolve preview |
| `GET/POST /admin/ai/prompts` + publish | Versioned prompts |
| `GET/PUT /admin/ai/rate-limit-policies` | Explicit rate-limit CRUD |
| `GET/PUT /admin/ai/budget-policies` | Shared hard budgets |
| `GET /admin/ai/invocations` / `usage` | Ledger and aggregates |

There is no legacy `/admin/ai/policy` JSON surface.

## Operator assistant

The operator assistant is session-authenticated:

```text
POST /admin/assistant/chat
```

Request body:

```json
{
  "message": "Show me the latest failed jobs",
  "session_id": "optional-client-session-label",
  "confirmation_token": null,
  "pending_tool": null
}
```

Client session labels are scoped to the authenticated user id. A client cannot
join another user's conversation by reusing a label.

The response is one of:

```json
{"kind": "message", "text": "..."}
```

or:

```json
{
  "kind": "pending_confirmation",
  "token": "opaque-token",
  "tool": "capability.id"
}
```

Mutating or destructive tool calls require explicit confirmation. The assistant
must not execute the handler before confirmation succeeds. Denials occur before
the handler span and leave no business side effect.

The operator profile controls:

- instructions and locale
- allowed tool/source names
- capability and document sources
- escalation turn limit and queue
- optional skills

Tools are projected from the Capability catalog. Authorization still comes from
the acting principal; the assistant is not a privileged bypass.

## Customer assistant

Customer-facing routes:

```text
POST /assistant/chat
POST /assistant/escalate
```

They require a signed customer bearer session, not an Admin cookie. Set
`FORGE_CUSTOMER_SESSION_SECRET` to at least 32 bytes before enabling this path.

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
