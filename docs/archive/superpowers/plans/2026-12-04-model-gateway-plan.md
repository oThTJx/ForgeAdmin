> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Model Gateway and Policy Implementation Plan (0.3, Plan 3A)

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` in this session. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make multi-vendor, multi-model usage explicit and configurable: each purpose (chat, tool use, summary, embedding, judge) resolves to a model by policy, with capability filtering, fallback, budgets, and telemetry — without rebuilding a proxy.

**Architecture:** `forge-model` owns a model registry (capabilities, context, price), an `[ai]` profile section (providers, purposes, fallback, limits), and a deterministic resolver. Provider adapters sit behind `rig`; an optional `gateway_url` routes everything through LiteLLM/Portkey when an enterprise already has one. The assistant and durable runs call by purpose, never by hard-coded model name.

**Tech Stack:** Rust 1.85+, Tokio, `rig`, serde, reqwest (adapter only), `forge-obs`, Postgres only for usage records.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md` (Agent Substrate: Model policy)

**Depends on:** Plan 0 Final Checkpoint. Independent of Plans 1–2; required by
Plan 3B (assistant).

**Status:** 0.3 track, Plan 3A. Optional for projects with no AI: feature `ai` off means no clients, no keys, no tables.

## Global Constraints

- No model name is hard-coded in product code; callers pass a `Purpose`.
- Capability eligibility is enforced before a model is chosen (tools, JSON, vision, context).
- Fallback never downgrades a tool-use call to a model without tool support.
- Keys come from env or a secret store; `[ai]` stores `api_key_env` only, never a key.
- Per-run/session/tenant budgets; over-budget fails closed instead of silently degrading.
- External gateways are supported by `gateway_url`; no virtual-key or proxy logic is built in.
- Every call records provider, model, purpose, tokens, cost, latency, fallback reason.
- No LLM-based router in 0.3; routing is deterministic and auditable.

## Review Focus

- A tool-use request never lands on a non-tool model.
- A model whose context is too small is filtered before the call.
- A 429 gets one same-model retry; if it repeats, the next eligible fallback runs
  once; if it also fails, the original error surfaces with the fallback reason.
- Over-budget requests are rejected before spending tokens.
- Keys never appear in logs or error bodies.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Capability metadata drifts from vendor reality | High | Registry is reviewed config; eval gate per purpose |
| Silent fallback changes answer quality | High | Fallback reason recorded; tool-use eligibility filter |
| Cost accounting misses streaming usage | Med | Usage from final provider event; reconcile per request |
| Gateway passthrough double-charges budgets | Med | When `gateway_url` is set, local budget is advisory; document owner |
| New provider needs SDK forks | Med | OpenAI-compatible adapter first; native adapters isolated |

## Open Questions

- Anthropic native adapter in 0.3 or rely on an OpenAI-compatible gateway? Decided:
  adapter interface only, native implementation deferred.
- Embedding provider is part of `[ai]` or the knowledge plan? Decided: `[ai]`, used
  by Plan 3B Task 13.

---

### Task 1: Model Registry and `[ai]` Configuration

**Files:**
- Create: `crates/runtime/forge-model/{Cargo.toml,src/lib.rs,src/registry.rs,src/config.rs}`
- Modify: `Cargo.toml`, `apps/forge-admin/server/profile.toml`
- Test: `crates/runtime/forge-model/tests/config.rs`

**Interfaces:**

```rust
pub enum Purpose { Chat, ToolUse, Summarize, Embed, Rerank, Extract, Judge }
pub struct ModelId(pub String);

pub struct ModelCapabilities {
    pub tools: bool,
    pub json_schema: bool,
    pub vision: bool,
    pub streaming: bool,
}

pub struct ModelDescriptor {
    pub id: String,
    pub provider: String,
    pub capabilities: ModelCapabilities,
    pub context_window: u32,
    pub cost_per_1k_input: f64,
    pub cost_per_1k_output: f64,
}

pub struct AiConfig {
    pub default: ModelId,
    pub purposes: HashMap<Purpose, ModelId>,
    pub providers: HashMap<String, ProviderConfig>,
    pub fallback: HashMap<Purpose, Vec<ModelId>>,
    pub limits: AiLimits,
    pub gateway_url: Option<String>,
}

pub struct ProviderConfig {
    pub base_url: String,
    pub api_key_env: String,
    pub gateway_url: Option<String>,
}
pub struct AiLimits {
    pub max_cost_per_run_micros: u64,
    pub max_tokens_per_call: u32,
}
pub enum ConfigError {
    UnknownModel { purpose: String, model: String },
    Invalid(String),
}

pub fn load_ai_config(profile: &ProfileManifest) -> Result<AiConfig, ConfigError>;
```

- Invalid model id, missing provider, or a purpose pointing at an unknown model
  fails at startup with the offending key.

- [x] **Step 1: Write the failing config test**

A profile with `tool_use = "no-such-model"` returns `UnknownModel { purpose, model }`.
A valid profile resolves `chat → default`.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-model --test config`
Expected: FAIL.

- [x] **Step 3: Implement registry and loader**

Parse TOML; validate that every purpose model exists and its provider is configured.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-model`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-model Cargo.toml apps
git commit -m "feat: model registry and ai config"
```

### Task 2: Provider Adapters

**Files:**
- Create: `crates/runtime/forge-model/src/provider.rs`, `src/openai_compat.rs`
- Modify: `src/lib.rs`, `Cargo.toml` (rig, reqwest behind the adapter)
- Test: `crates/runtime/forge-model/tests/provider.rs`

**Interfaces:**

```rust
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

pub enum MessageRole { System, User, Assistant, Tool }
pub struct Message { pub role: MessageRole, pub content: String }
pub struct ToolCall { pub id: String, pub name: String, pub arguments: serde_json::Value }
pub struct Usage { pub input_tokens: u32, pub output_tokens: u32 }
pub struct Completion {
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
}

pub struct CompletionRequest {
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub json_schema: Option<serde_json::Value>,
    pub max_tokens: Option<u32>,
}

pub trait Provider: Send + Sync {
    fn complete<'a>(&'a self, req: CompletionRequest)
        -> Pin<Box<dyn Future<Output = Result<Completion, ProviderError>> + Send + 'a>>;
}
```

```rust
pub enum ProviderError {
    RateLimited,
    Server(String),
    Timeout,
    Invalid(String),
}
```

- `OpenAiCompatProvider` covers DeepSeek/Qwen/Moonshot/vLLM/Ollama/LiteLLM/Portkey
  via `base_url`.
- Tool calls and usage are mapped into the shared `Completion` type.

- [x] **Step 1: Write the failing provider test**

Against a local fixture server, a tool-use response yields one tool call and
usage; a 429 maps to `RateLimited`.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-model --test provider`
Expected: FAIL.

- [x] **Step 3: Implement the adapter**

Reuse `rig` where it fits; keep provider-specific mapping in this crate.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-model`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-model
git commit -m "feat: openai-compatible provider adapter"
```

### Task 3: Purpose Routing and Eligibility

**Files:**
- Create: `crates/runtime/forge-model/src/router.rs`
- Modify: `src/lib.rs`
- Test: `crates/runtime/forge-model/tests/router.rs`

**Interfaces:**

```rust
pub struct Requirements {
    pub tools: bool,
    pub json_schema: bool,
    pub vision: bool,
    pub min_context: u32,
}

pub fn resolve(config: &AiConfig, purpose: Purpose, req: Requirements)
    -> Result<ModelId, RouteError>;
```

```rust
pub enum RouteError {
    NoEligibleModel { purpose: Purpose, missing: Vec<&'static str> },
    UnknownModel(String),
}
```

- Deterministic: purpose mapping → eligibility filter → fallback chain.
- `NoEligibleModel { purpose, missing: ["tools"] }` is explicit.
- Tenant/profile override, when present, is applied before global defaults.

- [x] **Step 1: Write the failing routing tests**

`tool_use` with tools skips a model whose `tools = false` and picks the next
fallback. A context requirement larger than every model fails with
`NoEligibleModel`.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-model --test router`
Expected: FAIL.

- [x] **Step 3: Implement the resolver**

No randomness, no model-based routing.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-model`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-model
git commit -m "feat: deterministic purpose routing"
```

### Checkpoint: after Tasks 1–3

- [x] Config, provider, and routing suites pass
- [x] A tool-use request cannot land on a non-tool model
- [x] Human review before budgets and fallback behavior

### Task 4: Retry, Fallback, Circuit Breaker, Timeout

**Files:**
- Create: `crates/runtime/forge-model/src/executor.rs`
- Modify: `src/router.rs`
- Test: `crates/runtime/forge-model/tests/fallback.rs`

**Interfaces:**
- One retry for `429`/`5xx` on the same model, then one attempt on the next
  eligible fallback; no unbounded retry loop.
- Circuit opens after 3 consecutive failures for 30s; half-open probe.
- Timeout per call; cancellation propagates.
- Fallback reason (`rate_limited`, `server_error`, `timeout`) and the attempted
  model ids are part of the result metadata.
- Produces the facade used by the assistant and runs:

```rust
pub struct ModelGateway { /* AiConfig + providers + executor */ }
pub enum GatewayError {
    Route(RouteError),
    BudgetExceeded,
    Provider(ProviderError),
}
impl ModelGateway {
    pub fn new(config: AiConfig) -> Result<Self, ConfigError>;
    pub async fn complete(
        &self,
        purpose: Purpose,
        req: CompletionRequest,
    ) -> Result<Completion, GatewayError>;
}
```

- [x] **Step 1: Write the failing fallback test**

Primary returns 429 twice; executor falls back once and succeeds, recording
`fallback_reason = rate_limited`. A non-tool fallback is skipped for tool use.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-model --test fallback`
Expected: FAIL.

- [x] **Step 3: Implement executor**

- [x] **Step 4: Verify**

Run: `cargo test -p forge-model`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-model
git commit -m "feat: retries, fallback, and circuit breaker"
```

### Task 5: Usage, Budgets, and Telemetry

**Files:**
- Create: `crates/runtime/forge-model/src/usage.rs`
- Modify: `src/executor.rs`, `apps/forge-admin/server/src/wiring/modules.rs`
- Test: `crates/runtime/forge-model/tests/usage.rs`

**Interfaces:**
- `UsageRecord { purpose, provider, model, input_tokens, output_tokens, cost, latency_ms, fallback_reason, run_id? }`.
- `BudgetCheck { spent_micros: u64, reserved_micros: u64 }`; before the call the
  executor estimates `prompt_tokens` with the provider's tokenizer (fallback:
  `ceil(input_bytes / 4)`, recorded as `estimated: true`) and reserves
  `prompt_tokens * cost_per_1k_input + max_tokens * cost_per_1k_output`.
  Over-budget returns `BudgetExceeded` before the provider call.
- OTel span attributes + Langfuse event reuse `forge-obs`; no second telemetry stack.

- [x] **Step 1: Write the failing budget test**

A run with a $0.01 budget rejects a request estimated above it; the provider is
never called. Usage rows carry model and cost.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-model --test usage`
Expected: FAIL.

- [x] **Step 3: Implement accounting and telemetry**

- [x] **Step 4: Verify**

Run: `cargo test -p forge-model`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-model apps
git commit -m "feat: usage accounting and budgets"
```

### Task 6: Evaluation Gate and External Gateway

**Files:**
- Create: `scripts/model-eval/*.json`, `scripts/model-eval/run.mjs`
- Modify: `crates/runtime/forge-model/src/config.rs` (`gateway_url`)
- Test: `crates/runtime/forge-model/tests/gateway.rs`

**Interfaces:**
- Per-purpose golden cases: tool-call correctness, JSON validity, answer value.
- A model change requires the eval to pass for the affected purpose. CI runs the
  deterministic fixture suite; the live-model run is a recorded evidence package.
- `gateway_url` set → all requests go to that base URL; local budget becomes
  advisory and the owner is recorded in the config.

- [x] **Step 1: Write the failing gateway test**

With `gateway_url`, the adapter targets the gateway; without it, the provider
`base_url`. The eval script fails on a tool-call mismatch.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-model --test gateway`
Expected: FAIL.

- [x] **Step 3: Implement gateway passthrough and eval script**

- [x] **Step 4: Verify**

Run: `cargo test -p forge-model && node scripts/model-eval/run.cjs --dry-run`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-model scripts/model-eval
git commit -m "feat: model eval gate and gateway passthrough"
```

### Final Checkpoint (3A)

- [x] Multi-provider config resolves by purpose; tool-use never downgrades
- [x] Budgets and usage records work per run/session/tenant
- [x] Gateway passthrough tested; keys only from env
- [x] Plan 3B can call `Purpose::ToolUse` with no model name in product code
