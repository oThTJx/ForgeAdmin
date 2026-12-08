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
| `assistant` | Operator/customer assistant runtime, conversation persistence, knowledge-base source | `[ai]` and at least one `[assistant.*]` profile |
| `mcp-http` | Read-only MCP endpoint at `POST /mcp` | An authenticated session |
| `agent-run` | Durable run store, run trigger, review endpoint | `[agent.runs]` |
| `module-case-analysis` | Optional **Proof** case-analysis run tracer (not product CCC) | `agent-run`, case-analysis Bundle/Profile, `[agent.runs]` |
| `otel` | OTLP tracing export and W3C propagation | `FORGE_OTLP_ENDPOINT` for export |

Example builds:

```powershell
cargo run -p forge-admin-server --features assistant
cargo run -p forge-admin-server --features mcp-http
cargo run -p forge-admin-server --features agent-run
cargo run -p forge-admin-server --features agent-run,module-case-analysis
```

The Admin model/provider/routing policy API is available without the assistant
feature so operators can prepare policy before enabling chat.

## Model gateway

Application code requests a model by purpose; provider adapters resolve the
configured model and fallback chain. Product code must not hard-code vendor model
names.

Supported purpose keys:

- `chat`
- `tool_use`
- `summarize`
- `embed`
- `rerank`
- `extract`
- `judge`

The checked-in profile demonstrates a minimal OpenAI-compatible setup:

```toml
[ai]
default = "openai/gpt-4o-mini"

[ai.purposes]
chat = "openai/gpt-4o-mini"
tool_use = "openai/gpt-4o-mini"
summarize = "openai/gpt-4o-mini"
embed = "openai/text-embedding-3-small"

[ai.providers.openai]
base_url = "https://api.openai.com/v1"
api_key_env = "OPENAI_API_KEY"

[ai.limits]
max_cost_per_run_micros = 5000000
max_tokens_per_call = 8192

[[ai.models]]
id = "openai/gpt-4o-mini"
provider = "openai"
tools = true
json_schema = true
vision = false
streaming = true
context_window = 128000
cost_per_1k_input = 0.15
cost_per_1k_output = 0.6
```

Each model record declares the capabilities used for eligibility checks. A
purpose that requires tools, JSON schema, vision, streaming, or a context window
must resolve to a model that supports it.

### Provider credentials

Credentials come from one of two places:

1. The environment variable named by `api_key_env`.
2. The integrations AI vault, written through the Admin AI provider page.

The vault value takes precedence. This enables a credential HotSwap without
mutating process environment variables. Provider `base_url` and model policy can
also use an external OpenAI-compatible gateway when the deployment already has
one.

Never put raw provider keys in Profile TOML, source control, logs, or issue
reports.

### Admin policy API

The host exposes session-authenticated Admin routes:

| Method and path | Purpose |
|-----------------|---------|
| `GET /admin/ai/policy` | Current policy, source, providers, models, routing |
| `PUT /admin/ai/providers` | Update provider definitions and optional vault secrets |
| `PUT /admin/ai/models` | Replace registered model metadata |
| `PUT /admin/ai/routing` | Update default, purposes, and fallback chains |
| `POST /admin/ai/resolve` | Resolve a purpose to a model and validate capability match |
| `POST /admin/ai/providers/{id}/test` | Test provider reachability |
| `POST /admin/ai/reset` | Reset the database overlay to the Profile baseline |

Use reset when an experimental policy change must be rolled back.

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
