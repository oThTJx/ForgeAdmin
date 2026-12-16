> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Unified Multi-Model Gateway Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the single-protocol, single-credential model policy path with one typed `AiGateway` surface that supports multi-provider protocols, multi-key credentials, extensible RouteKey use cases, versioned prompts, single-Operation deployments, typed billing, rate limits, fallback, and auditable invocations.

**Architecture:** Add a first-class optional `forge.module.ai` Module whose stable cross-module contract lives in `forge-module-ai-api`. Keep `forge-model` as the immutable-snapshot routing/execution engine, put concrete HTTP/SSE/WebSocket implementations in a compiled adapter crate, and move AI configuration/menu/routes out of the Admin host into Module Contributions.

**Tech Stack:** Rust 1.85+, Tokio, Axum, serde, reqwest, tokio-tungstenite, async-trait, SQLx/Forge Executor, PostgreSQL, `forge-obs`, `forge-secret`, React 19, Ant Design Pro, TanStack Query, Vitest, Playwright, Cargo fixture servers.

**Spec:** `docs/superpowers/specs/2026-12-09-unified-ai-model-gateway-design.md`

**Status (2026-12-09):** Implementation has landed and is verified through the
current focused gateway/provider suites. The checkbox list below is retained as
the original execution transcript; it is not the authoritative completion
status. Current verification lives in `docs/TESTING.md` and CI.

## Global Constraints

- Business code uses `RouteKey`; it never names a vendor or upstream model.
- `AiGateway::invoke` is the only request/response execution entry; `open_realtime` and `poll_media` are lifecycle-specific gateway methods, not alternate implementations.
- `ModelInvocation { route, request }` owns RouteKey; `CallContext` never owns RouteKey.
- Route is runtime configuration; adding a project use case must not add a core enum variant.
- Provider Connection supports multiple Credentials with independent priority, weight, limits, health, and cooldown.
- One Model Deployment stores exactly one Operation, Adapter, endpoint and capability set.
- Tool/JSON/modality/context requirements are enforced before provider I/O.
- Fallback never downgrades an Operation requirement.
- Secrets exist only behind the platform `SecretStore` and an in-memory lease; they never enter logs, traces, errors, API DTOs, or invocation rows.
- AI depends on `platform.secrets`, not the complete `forge.module.integrations`.
- Hard budgets/quotas use a shared PostgreSQL `BudgetLedger`; in-memory admission is only a per-process fast path.
- Connection-level admission is acquired before credential selection; credential/deployment admission is acquired after the selected key is known.
- `ControlPlaneSnapshot` is immutable per invocation; all config rows used by one call come from the same version.
- Billing uses typed `BillingScheme`; missing usage/price units fail closed.
- Gateway calls never run inside a business DB transaction or hold business row locks during provider I/O.
- Prompt versions are immutable after publish.
- Invocation and Attempt are separate persisted records; outcome-unknown calls are explicit.
- Local RPM/TPM limits must be labelled per-process unless a distributed Admission Adapter is configured.
- AI is an optional Module/profile surface; feature off means no route, table, provider dependency, or UI page.
- No `Purpose` compatibility parse, legacy policy JSON import, dual-read/dual-write, old-key alias or temporary runtime shim.
- Keep Forge vocabulary to Module / Bundle / Profile / Seam / Contribution. Route/Prompt/Provider/Model are AI Module domain terms.
- No dynamic plugin loading, arbitrary scripts, public OpenAI-compatible proxy, second HTTP framework, or second cache authority.
- All database changes use `MigrationContribution`; never edit frozen host migration SQL.
- All Admin pages use TanStack Query and explicit query keys; no custom page-resource cache.
- Apply `scripts/check-standards.ps1`, `scripts/check-dep-edges.ps1`, `node scripts/check-admin-frontends.mjs`, and `scripts/check-strip-matrix.ps1` wherever the changed surface requires them.

## Review Focus

- Tool/JSON/modality/context requirements must fail before provider I/O when no
  candidate qualifies.
- A 429 must cool down only the selected credential, prefer another credential for the same Deployment, and respect `Retry-After`.
- A network failure after request dispatch must be recorded as `outcome_unknown` unless the Adapter can prove safe replay.
- Prompt variables and output Schema must be validated before provider I/O, and the persisted invocation must identify the exact published version/hash.
- Feature-off builds must expose no AI route, migration, menu, UI component, provider adapter, or dependency.

## Delivery Milestones

- **M1 Core engine (Tasks 1–14):** contracts, secret seam, route/snapshot, adapters, prompts, credentials, admission, billing and executor. New code may be feature-isolated; no runtime cutover.
- **M2 Control plane and clean cutover (Tasks 15–19):** persistence, AI Module, Admin API, Assistant/Runs cutover and deletion of all old AI runtime files.
- **M3 Product surface (Tasks 20–26):** Admin UI, operations evidence, conformance and documentation. Final state contains one AI path only.

---

## File Structure Map

### Contracts and Engine

- `crates/modules/forge-module-ai-api/src/lib.rs` — stable exports.
- `crates/modules/forge-module-ai-api/src/types.rs` — RouteKey, operations, requests, responses, usage, errors.
- `crates/modules/forge-module-ai-api/src/gateway.rs` — `AiGateway` trait and futures.
- `crates/runtime/forge-secret/src/lib.rs` — platform `SecretRef`, async `SecretStore` and env/vault resolver slot; reuse `forge-config::SecretString`.
- `crates/runtime/forge-model/src/lib.rs` — engine exports only.
- `crates/runtime/forge-model/src/adapter.rs` — ProviderAdapter SPI, AdapterCall and AdapterRegistry.
- `crates/runtime/forge-model/src/preset.rs` — versioned Provider Preset catalog and endpoint/auth/capability defaults.
- `crates/runtime/forge-model/src/snapshot.rs` — immutable control-plane snapshot and versioned hot-swap assembly.
- `crates/runtime/forge-model/src/route.rs` — route definitions and deterministic resolution.
- `crates/runtime/forge-model/src/prompt.rs` — prompt compiler, strict variables, version snapshot.
- `crates/runtime/forge-model/src/credential.rs` — credential filtering/selection and cooldown.
- `crates/runtime/forge-model/src/admission.rs` — admission pipeline, leases, memory controller.
- `crates/runtime/forge-model/src/budget.rs` — shared budget ledger contract and reservation types.
- `crates/runtime/forge-model/src/billing.rs` — typed BillingScheme and usage-cost calculation.
- `crates/runtime/forge-model/src/persistence.rs` — invocation/attempt/media-job sink contracts.
- `crates/runtime/forge-model/src/executor.rs` — invoke pipeline, retry/fallback, usage settlement.
- `crates/runtime/forge-model/src/usage.rs` — usage units, cost calculation, invocation snapshots.
- `crates/runtime/forge-model/src/error.rs` — internal/provider error mapping.

### Compiled Adapters

- `crates/adapters/forge-model-providers/src/lib.rs` — built-in adapter registration.
- `crates/adapters/forge-model-providers/src/http.rs` — guarded HTTP/SSE client and error normalization.
- `crates/adapters/forge-model-providers/src/openai_chat.rs` — Chat Completions.
- `crates/adapters/forge-model-providers/src/openai_responses.rs` — Responses.
- `crates/adapters/forge-model-providers/src/anthropic_messages.rs` — Messages.
- `crates/adapters/forge-model-providers/src/vector.rs` — embedding/rerank.
- `crates/adapters/forge-model-providers/src/translation.rs` — segment/glossary translation normalization.
- `crates/adapters/forge-model-providers/src/media.rs` — image/audio/video common operation models.
- `crates/adapters/forge-model-providers/src/realtime.rs` — realtime session contract.
- `crates/adapters/forge-model-providers/tests/fixtures/` — deterministic mock payloads.

### Module and Admin Backend

- `crates/modules/forge-module-ai/src/lib.rs` — Module descriptor and Contributions.
- `crates/modules/forge-module-ai/src/schema.rs` — migration fragments.
- `crates/modules/forge-module-ai/src/store.rs` — connection/model/route/prompt/invocation stores.
- `crates/modules/forge-module-ai/src/routes.rs` — Admin HTTP.
- `apps/forge-admin/server/src/module_builds.rs` — typed AI Module factory.
- `apps/forge-admin/server/src/host_services.rs` — typed AI service slot.
- `apps/forge-admin/server/src/wiring/ai.rs` — build gateway from persisted config and vault.
- Remove: `apps/forge-admin/server/src/ai_policy.rs`,
  `apps/forge-admin/server/src/http/ai_policy.rs`,
  and legacy provider assembly in `apps/forge-admin/server/src/wiring/ai_gateway.rs`.

### Frontend

- `apps/forge-admin/web/src/admin/modules/ai/api.ts` — typed Admin API.
- `apps/forge-admin/web/src/admin/query/keys.ts` — add `adminQueryKeys.ai.*`; do
  not create a parallel query-key registry.
- `apps/forge-admin/web/src/admin/modules/ai/types.ts` — DTOs.
- `apps/forge-admin/web/src/admin/modules/ai/OverviewPage.tsx`
- `apps/forge-admin/web/src/admin/modules/ai/ConnectionsPage.tsx`
- `apps/forge-admin/web/src/admin/modules/ai/CredentialPool.tsx`
- `apps/forge-admin/web/src/admin/modules/ai/ModelsPage.tsx`
- `apps/forge-admin/web/src/admin/modules/ai/RoutesPage.tsx`
- `apps/forge-admin/web/src/admin/modules/ai/PromptsPage.tsx`
- `apps/forge-admin/web/src/admin/modules/ai/InvocationsPage.tsx`
- `apps/forge-admin/web/src/admin/modules/ai/UsagePage.tsx`

### Docs and Gates

- `docs/ADR/026-ai-model-gateway.md`
- `docs/AI-PLATFORM.md`
- `docs/CONFIGURATION.md`
- `docs/TESTING.md`
- `docs/TROUBLESHOOTING.md`
- `docs/ops/AI-MODEL-GATEWAY.md`
- `scripts/model-conformance/run.mjs`
- `scripts/model-conformance/fixtures/*.json`

---

### Task 1: Freeze the ADR and Stable AI API Crate

**Files:**
- Create: `docs/ADR/026-ai-model-gateway.md`
- Create: `crates/modules/forge-module-ai-api/Cargo.toml`
- Create: `crates/modules/forge-module-ai-api/src/lib.rs`
- Create: `crates/modules/forge-module-ai-api/src/gateway.rs`
- Create: `crates/modules/forge-module-ai-api/src/types.rs`
- Modify: `Cargo.toml`
- Test: `crates/modules/forge-module-ai-api/tests/contract.rs`

**Interfaces:**
- Produces: `RouteKey`, `OperationKind`, `AdapterId`, `BillingScheme`, `CallContext`, `ModelInvocation`, `ModelRequest`, `RealtimeInvocation`, `RealtimeRequest`, `InvocationOutcome`, `ModelResponse`, `MediaJobHandle`, `RealtimeSession`, `AiError`, `AiGateway`.
- Produces: `pub struct ModelInvocation { pub route: RouteKey, pub request: ModelRequest }`.
- Produces: `pub struct RealtimeInvocation { pub route: RouteKey, pub request: RealtimeRequest }`.
- Produces: `pub trait AiGateway: Send + Sync` with `invoke`, `stream`, `open_realtime`, and `poll_media`.
- Produces: `pub type AiFuture<'a> = Pin<Box<dyn Future<Output = Result<InvocationOutcome, AiError>> + Send + 'a>>;`.
- Produces: `AiStreamFuture<'a>` returning `Result<ModelStream, AiError>` with
  terminal usage/error events.
- Produces: `RealtimeFuture<'a>` returning `Result<RealtimeSession, AiError>`.
- Produces: `MediaJobFuture<'a>` returning `Result<MediaJobState, AiError>`.

- [ ] **Step 1: Write the failing contract test**

```rust
#[test]
fn route_key_rejects_invalid_segments() {
    assert!(RouteKey::parse("support.reply").is_ok());
    assert!(RouteKey::parse("Support.reply").is_err());
    assert!(RouteKey::parse("support..reply").is_err());
}

#[test]
fn request_kind_mismatch_is_a_stable_error() {
    let err = AiError::route_kind_mismatch(
        RouteKey::parse("knowledge.embed").unwrap(),
        OperationKind::Embedding,
        OperationKind::Chat,
    );
    assert_eq!(err.code(), "AI_ROUTE_KIND_MISMATCH");
}

#[test]
fn route_belongs_to_invocation_not_call_context() {
    let invocation = ModelInvocation::new(
        RouteKey::parse("knowledge.embed").unwrap(),
        ModelRequest::Embedding(EmbeddingRequest::texts(vec!["a".into()])),
    );
    assert_eq!(invocation.route.as_str(), "knowledge.embed");
}

#[test]
fn realtime_route_is_bound_to_realtime_invocation() {
    let invocation = RealtimeInvocation::new(
        RouteKey::parse("assistant.operator.realtime").unwrap(),
        RealtimeRequest::default(),
    );
    assert_eq!(invocation.route.as_str(), "assistant.operator.realtime");
}
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-ai-api --test contract -v`  
Expected: FAIL because the crate and types do not exist.

- [ ] **Step 3: Define the ADR and API types**

ADR must record: Forge-internal gateway, RouteKey instead of Purpose, compiled
Adapter SPI, versioned Provider Presets, multi-credential connections, platform
secret seam, shared hard-budget ledger, AI as an optional first-class Module,
media-poll/realtime lifecycle methods, and no public proxy.

`types.rs` must contain the exact OperationKind variants from the spec,
`ModelInvocation`, a `MediaRef`, normalized chat items, typed translation
segments/glossary, common/operation params, request enum, `InvocationOutcome`,
media-job handle, usage units, typed `BillingScheme`, attempt summary,
`ProviderFeedback`, control-plane version, and frozen error-code strings.
Realtime is opened through `open_realtime`, not encoded as an ordinary request
variant. `CallContext` must not contain an Executor, UnitOfWork or transaction
handle. `ModelRequest` must not contain a second `streaming` flag; callers use
`AiGateway::stream` and the terminal stream event carries usage.
`RealtimeRequest` contains modalities, PromptRef, voice, VAD/turn detection,
output format and tools; RouteKey lives in `RealtimeInvocation`.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-module-ai-api --test contract -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/modules/forge-module-ai-api docs/ADR/026-ai-model-gateway.md
git commit -m "feat: define unified AI gateway contract"
```

### Task 2: Introduce the Platform Secret Seam

**Files:**
- Create: `crates/runtime/forge-secret/Cargo.toml`
- Create: `crates/runtime/forge-secret/src/lib.rs`
- Create: `crates/runtime/forge-secret/tests/secret_store.rs`
- Modify: `Cargo.toml`
- Modify: `crates/modules/forge-module-integrations/Cargo.toml`
- Modify: `crates/modules/forge-module-integrations/src/ai_vault.rs`
- Modify: `apps/forge-admin/server/src/wiring/integrations_runtime.rs`

**Interfaces:**
- Produces: `SecretRef::{Vault, Env}` and `SecretStoreSlot`; reuses
  `forge_config::SecretString` rather than defining a second redacted-secret type.
- Produces: `SecretStore::resolve(&SecretRef)`, `put`, `delete`, `exists`.
- Consumes: existing Integrations encrypted connection vault.

- [ ] **Step 1: Write the failing secret tests**

Assert:

- `forge_config::SecretString` debug/display never reveals the value;
- missing env/vault refs return a stable non-secret error;
- vault writes round-trip through the Integrations adapter;
- AI code resolves env and vault refs through the same trait;
- secret write failure leaves the previous `SecretRef` metadata valid.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-secret --test secret_store -v`  
Expected: FAIL.

- [ ] **Step 3: Implement the platform seam**

Move or wrap the existing AI vault mechanics behind `SecretStore`; do not make
AI depend on the complete Integrations Module. Keep secret namespacing
`ai/credential/<id>` and an env resolver for profile bootstrap, CI and explicit
deployment secret sources. Product code must not contain legacy secret aliases.
Integrations advertises `provides("platform.secrets")` only when its
`SecretStoreSlot` is bound; the AI Module consumes that seam.

- [ ] **Step 4: Verify**

Run:  
`cargo test -p forge-secret --test secret_store -v`  
`cargo test -p forge-module-integrations`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/runtime/forge-secret crates/modules/forge-module-integrations apps/forge-admin/server/src/wiring/integrations_runtime.rs
git commit -m "feat: add platform secret store seam"
```

### Task 3: Add Control Plane Snapshot and Route Resolution

**Files:**
- Create: `crates/runtime/forge-model/src/snapshot.rs`
- Create: `crates/runtime/forge-model/src/route.rs`
- Modify: `crates/runtime/forge-model/src/lib.rs`
- Test: `crates/runtime/forge-model/tests/control_plane_snapshot.rs`
- Test: `crates/runtime/forge-model/tests/route_resolution.rs`

**Interfaces:**
- Consumes: `RouteKey`, `OperationKind`, `OperationCapabilities`, `RouteRequirements`.
- Produces: `ControlPlaneSnapshot { version: u64, connections: Arc<BTreeMap<String, ProviderConnection>>, deployments: Arc<BTreeMap<String, ModelDeployment>>, routes: Arc<RouteCatalog>, prompts: Arc<PromptCatalog>, admission_policies: Arc<AdmissionPolicyCatalog>, budget_policies: Arc<BudgetPolicyCatalog> }`.
- Produces: `SnapshotStore::build(candidate) -> Result<ControlPlaneSnapshot, SnapshotError>` and atomic live replacement.
- Produces: `RouteDefinition`, `RouteTarget`, `ResolvedRoute`, `RouteResolver::resolve(&ControlPlaneSnapshot, &RouteContext) -> Result<ResolvedRoute, RouteError>`.
- Produces: `ResolvedRoute { definition_version, operation, prompt_binding, ordered_targets, requirements, params }`.
- Consumes each Deployment's singular `operation`, `endpoint` and
  `OperationCapabilities`.

- [ ] **Step 1: Write the failing resolver tests**

Tests must prove:

- snapshot build validates every reference before publishing a new version;
- an in-flight invocation keeps its original snapshot while a newer version is published;
- routes/deployments/prompts from different control-plane versions cannot mix;
- tenant route wins over global route;
- missing Route returns `AI_ROUTE_NOT_FOUND`;
- Route operation mismatch returns `AI_ROUTE_KIND_MISMATCH`;
- a tools-required Route excludes a non-tool target before execution;
- an embedding Route only accepts Deployments whose singular operation is Embedding;
- `invoke` ignores the streaming capability; `stream` rejects a Deployment that
  does not support streaming;
- target order is preserved and duplicate target ids are rejected.

- [ ] **Step 2: Run RED**

Run:  
`cargo test -p forge-model --test control_plane_snapshot -v`  
`cargo test -p forge-model --test route_resolution -v`  
Expected: FAIL with missing resolver/types.

- [ ] **Step 3: Implement deterministic resolution**

Build candidate control-plane data off-path, validate references and
capabilities, then atomically replace the live snapshot. Resolution reads one
snapshot, merges target overrides, and returns capability-filtered candidates.
It must not perform HTTP, DB writes, budget reservation, or credential
selection.

- [ ] **Step 4: Verify**

Run:  
`cargo test -p forge-model --test control_plane_snapshot -v`  
`cargo test -p forge-model --test route_resolution -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/runtime/forge-model
git commit -m "feat: add versioned AI control plane and route resolution"
```

### Task 4: Add the Adapter SPI and Guarded HTTP Fixture Harness

**Files:**
- Create: `crates/runtime/forge-model/src/adapter.rs`
- Create: `crates/runtime/forge-model/tests/adapter_contract.rs`
- Modify: `crates/runtime/forge-model/src/lib.rs`
- Create: `crates/adapters/forge-model-providers/Cargo.toml`
- Create: `crates/adapters/forge-model-providers/src/lib.rs`
- Create: `crates/adapters/forge-model-providers/src/http.rs`
- Create: `crates/adapters/forge-model-providers/tests/harness.rs`
- Modify: `Cargo.toml`

**Interfaces:**
- Consumes: `AdapterId`, `ModelRequest`, `ModelOutput`, `EndpointBinding`, `CredentialLease`.
- Produces from `forge-model`: `AdapterRegistry`, `ProviderAdapter`,
  `AdapterCall<'a> { connection, deployment, endpoint, credential, request, deadline }`.
- Produces: `ProviderAdapter::invoke(AdapterCall<'_>) -> AdapterFuture<'_>`.
- Produces: `ProviderAdapter::supports(OperationKind) -> bool`.
- Produces optional lifecycle methods
  `start_media`, `poll_media`, `cancel_media`, and `open_realtime`; unsupported
  methods return `AI_UNSUPPORTED_OPERATION`.
- Produces: `AdapterOutcome { output, usage, feedback, provider_request_id }`.
- Produces: normalized `ProviderFeedback` for Retry-After and remaining/reset headers.
- Produces from `forge-model-providers`: `GuardedHttpClient` and
  `register_builtins(&mut AdapterRegistry)`.
- Dependency direction: `forge-model-providers -> forge-model -> AI API`.
  `forge-model` must never depend on the adapter implementation crate.

- [ ] **Step 1: Write the failing harness tests**

First write `forge-model` registry contract tests for duplicate/missing adapter
ids and unsupported lifecycle methods. Then use a local Axum/Tokio fixture
server in the provider crate to assert:

- a JSON response is parsed through the registry;
- redirects are disabled;
- a private/loopback base URL is rejected unless test-only policy explicitly allows it;
- timeout maps to `AI_DEADLINE_EXCEEDED`;
- `Retry-After` and remaining/reset headers are retained in normalized
  `ProviderFeedback`.

- [ ] **Step 2: Run RED**

Run:  
`cargo test -p forge-model --test adapter_contract -v`  
`cargo test -p forge-model-providers --test harness -v`  
Expected: FAIL.

- [ ] **Step 3: Implement the SPI and HTTP helpers**

Put the SPI and registry in `forge-model`. Use a reusable `reqwest::Client` in
the provider crate with no automatic redirect, common timeout, content-type
checks, bounded response size, and structured error mapping. Secret headers must
use a redacted debug wrapper.

- [ ] **Step 4: Verify**

Run:  
`cargo test -p forge-model --test adapter_contract -v`  
`cargo test -p forge-model-providers --test harness -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml crates/runtime/forge-model crates/adapters/forge-model-providers
git commit -m "feat: add model adapter SPI and guarded HTTP client"
```

### Task 5: Build the Provider Preset Catalog

**Files:**
- Create: `crates/runtime/forge-model/src/preset.rs`
- Create: `crates/runtime/forge-model/tests/preset.rs`
- Modify: `crates/runtime/forge-model/src/lib.rs`
- Modify: `crates/runtime/forge-model/Cargo.toml`

**Interfaces:**
- Produces: `ProviderPreset`, `PresetEndpoint`, `PresetRegistry`.
- Consumes: `AdapterId` from `forge-module-ai-api`.
- Produces built-in ids: `openai`, `azure_openai`, `anthropic`, `deepseek`,
  `moonshot_kimi`, `alibaba_bailian`, `volcengine_ark`,
  `custom_openai_compatible`.
- Preset fields: auth scheme, headers, per-Operation adapter/endpoint defaults,
  parameter schema/aliases, per-Operation capability defaults, rate-limit
  defaults, provider header aliases and provider error-code mappings.

- [ ] **Step 1: Write the failing preset matrix test**

```rust
#[test]
fn built_in_presets_pin_auth_and_chat_protocols() {
    let registry = PresetRegistry::builtins();
    assert_eq!(registry.get("openai").unwrap().auth, AuthScheme::Bearer);
    assert_eq!(
        registry.get("anthropic").unwrap().operation_defaults[&OperationKind::Chat].adapter_id,
        AdapterId::new("anthropic_messages")
    );
    assert!(registry.get("unknown").is_none());
}
```

The test matrix also asserts Bailian/Ark/Custom compatible Chat defaults,
Anthropic auth, Responses auth, OpenAI/Anthropic rate-limit header maps,
vendor-specific 429/quota codes, parameter aliases, unique preset versions, and
unknown protocol failure.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-model --test preset -v`  
Expected: FAIL.

- [ ] **Step 3: Implement the read-only catalog**

Built-ins are compiled Rust data. Admin may copy them into editable Connection/
Deployment drafts but cannot mutate the catalog at runtime. Preset version is
persisted in configuration and conformance snapshots.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-model --test preset -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/runtime/forge-model
git commit -m "feat: add provider preset catalog"
```

### Task 6: Implement OpenAI Chat Completions

**Files:**
- Create: `crates/adapters/forge-model-providers/src/openai_chat.rs`
- Create: `crates/adapters/forge-model-providers/tests/openai_chat.rs`
- Modify: `crates/adapters/forge-model-providers/src/lib.rs`

**Interfaces:**
- Produces: `OpenAiChatAdapter` with `AdapterId("openai_chat_completions")`.
- Supports: `Chat`; the translation operation composes this adapter through
  normalized translation prompts in Task 9.
- Maps: text/image/audio/video references, tools, tool results, JSON Schema,
  stream events, usage, provider request id and finish reason.

- [ ] **Step 1: Write failing adapter tests**

```rust
#[tokio::test]
async fn maps_tool_calls_and_usage() { /* fixture assertion */ }

#[tokio::test]
async fn rejects_reserved_provider_option_overrides() { /* model/messages/input */ }

#[tokio::test]
async fn stream_finishes_with_usage() { /* SSE fixture */ }
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-model-providers --test openai_chat -v`  
Expected: FAIL because the adapter is absent.

- [ ] **Step 3: Implement request/response mapping**

Normalize content parts, `tool_calls`, `tool_call_id`, usage details, reasoning
tokens, `finish_reason`, and provider request id. Preserve stable error mapping;
do not include response bodies containing secrets or user content in public
errors.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-model-providers --test openai_chat -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/adapters/forge-model-providers
git commit -m "feat: add OpenAI chat completions adapter"
```

### Task 7: Implement OpenAI Responses and Anthropic Messages

**Files:**
- Create: `crates/adapters/forge-model-providers/src/openai_responses.rs`
- Create: `crates/adapters/forge-model-providers/src/anthropic_messages.rs`
- Create: `crates/adapters/forge-model-providers/tests/openai_responses.rs`
- Create: `crates/adapters/forge-model-providers/tests/anthropic_messages.rs`
- Modify: `crates/adapters/forge-model-providers/src/lib.rs`

**Interfaces:**
- Produces: `OpenAiResponsesAdapter` with `AdapterId("openai_responses")`.
- Produces: `AnthropicMessagesAdapter` with `AdapterId("anthropic_messages")`.
- Both support: `Chat`; translation uses their canonical chat mapping in Task 9.

- [ ] **Step 1: Write failing protocol tests**

Responses tests cover top-level instructions/input items, image input, tool calls
and outputs, structured output, streaming final usage, and prior response id.

Messages tests cover system extraction, image blocks, `tool_use`/`tool_result`,
max-token field differences, usage, and streaming events.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-model-providers --test openai_responses --test anthropic_messages -v`  
Expected: FAIL.

- [ ] **Step 3: Implement both adapters**

Adapters consume the same canonical `ChatRequest` and produce the same
`ModelOutput::Chat`; no business branch may inspect protocol names.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-model-providers --test openai_responses --test anthropic_messages -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/adapters/forge-model-providers
git commit -m "feat: add Responses and Anthropic message adapters"
```

### Task 8: Implement Embedding and Rerank Operations

**Files:**
- Create: `crates/adapters/forge-model-providers/src/vector.rs`
- Create: `crates/adapters/forge-model-providers/tests/vector.rs`
- Modify: `crates/adapters/forge-model-providers/src/lib.rs`

**Interfaces:**
- Produces: `OpenAiEmbeddingAdapter` and `OpenAiStyleRerankAdapter`.
- Produces normalized outputs: `Vec<Embedding>`, `Vec<RerankHit>`.
- Records `embedding_count`, `dimensions`, `document_count`, input/output usage.

- [ ] **Step 1: Write failing vector tests**

Assert batch input encoding, dimensions, ordering, usage, vector length mismatch,
rerank top-n validation, document count, malformed responses, and rate-limit
headers.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-model-providers --test vector -v`  
Expected: FAIL.

- [ ] **Step 3: Implement vector adapters**

Rerank endpoint/path remains Deployment configuration; unsupported vendors use
a compiled adapter rather than arbitrary JSON injection.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-model-providers --test vector -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/adapters/forge-model-providers
git commit -m "feat: add embedding and rerank adapters"
```

### Task 9: Implement Translation Semantics

**Files:**
- Create: `crates/adapters/forge-model-providers/src/translation.rs`
- Create: `crates/adapters/forge-model-providers/tests/translation.rs`
- Modify: `crates/adapters/forge-model-providers/src/lib.rs`

**Interfaces:**
- Consumes: `TranslationRequest { source_language, target_language, segments, glossary, preserve_formatting, prompt }`.
- Produces: `ModelOutput::Translation(TranslationOutput)`.
- Produces: `TranslationAdapter` that composes Chat/Responses/Messages or a
  dedicated translation endpoint.

- [ ] **Step 1: Write failing translation tests**

Assert:

- every input segment id maps to exactly one output segment in the same order;
- auto-detect source language is returned when the provider supplies it;
- glossary entries are included in the provider request;
- conflicting glossary entries fail before provider I/O;
- formatting constraints survive the canonical response;
- missing output segment ids or reordered ids fail as invalid provider response.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-model-providers --test translation -v`  
Expected: FAIL.

- [ ] **Step 3: Implement the canonical translation bridge**

Chat-based translation must use the prompt registry or a caller-supplied
`PromptRef`; it may not silently append an unversioned translation instruction.
Dedicated endpoints must normalize into the same output shape.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-model-providers --test translation -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/adapters/forge-model-providers
git commit -m "feat: add canonical translation operation"
```

### Task 10: Add Media and Realtime Operation Contracts

**Files:**
- Create: `crates/adapters/forge-model-providers/src/media.rs`
- Create: `crates/adapters/forge-model-providers/src/realtime.rs`
- Create: `crates/adapters/forge-model-providers/tests/media.rs`
- Create: `crates/adapters/forge-model-providers/tests/realtime.rs`
- Modify: `crates/adapters/forge-model-providers/src/lib.rs`

**Interfaces:**
- Supports: image generation/edit, STT, TTS, video generation, realtime.
- Produces: `MediaOutput`, `MediaJobHandle`, `MediaJobState` (`accepted|running|completed|failed|cancelled`), `MediaUsage`.
- Produces: `RealtimeSession` with typed open/send/event/close methods.
- Consumes from Task 1: `AiGateway::open_realtime(RealtimeInvocation)` and
  `AiGateway::poll_media`.
- Produces: adapter methods `start_media`, `poll_media`, `cancel_media` and `open_realtime`.
- V1 status: Realtime/Video remain `Contract first` until a Deployment has a
  successful live conformance run.

- [ ] **Step 1: Write failing media tests**

Cover:

- image generation and edit result normalization;
- audio speech/transcription usage;
- asynchronous video accepted → poll → completed;
- polling a handle from another tenant/route is rejected;
- idempotency key retention;
- cancellation closes provider work;
- realtime handshake, event mapping, and close.
- UI/status data distinguishes `Contract first` from `Ready`.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-model-providers --test media --test realtime -v`  
Expected: FAIL.

- [ ] **Step 3: Implement the shared media state machine**

No Adapter may block an HTTP request indefinitely waiting for video completion;
the gateway returns an accepted job handle with a bounded poll contract.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-model-providers --test media --test realtime -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/adapters/forge-model-providers
git commit -m "feat: add media and realtime contracts"
```

### Task 11: Implement Prompt Compilation and Version Snapshots

**Files:**
- Create: `crates/runtime/forge-model/src/prompt.rs`
- Create: `crates/runtime/forge-model/tests/prompt.rs`
- Modify: `crates/runtime/forge-model/src/lib.rs`

**Interfaces:**
- Produces: `PromptDefinition`, `PromptVariable`, `PromptVersion`, `PromptBinding`.
- Produces: `compile_prompt(binding, variables, locale) -> CompiledPrompt`.
- Produces: `CompiledPrompt { items, output_schema, key, version, content_hash }`.

- [ ] **Step 1: Write failing prompt tests**

Assert:

- strict `{{ variable }}` rendering;
- missing required variables fails;
- unknown variables fails unless explicit `allow_extra`;
- locale fallback order;
- published versions are immutable;
- output Schema is retained;
- no expressions or includes outside declared fragments execute.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-model --test prompt -v`  
Expected: FAIL.

- [ ] **Step 3: Implement the restricted compiler**

Render only declared variables and fragments. Compute a stable SHA-256 hash over
canonical serialized content. Return the exact version/hash in the compiled
snapshot.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-model --test prompt -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/runtime/forge-model
git commit -m "feat: add versioned prompt compiler"
```

### Task 12: Implement the Credential Pool

**Files:**
- Create: `crates/runtime/forge-model/src/credential.rs`
- Create: `crates/runtime/forge-model/tests/credential_pool.rs`
- Modify: `crates/runtime/forge-model/src/lib.rs`

**Interfaces:**
- Produces: `ProviderCredential`, `CredentialHealth`, `CredentialLease`.
- Produces: `CredentialPool::select(&CredentialContext) -> Result<CredentialLease, CredentialError>`.
- Produces: `CredentialPool::record_success`, `record_failure`, `cool_down`.

- [ ] **Step 1: Write failing credential tests**

Assert priority order, stable weighted selection, disabled filtering, cooldown
filtering, same-Deployment retry on another key, expiry of cooldown, and sticky
selection for a realtime session key.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-model --test credential_pool -v`  
Expected: FAIL.

- [ ] **Step 3: Implement selection without secrets**

The pool stores references and metadata; secret loading is an injected
`SecretStore`. Selection logs only credential id and reason.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-model --test credential_pool -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/runtime/forge-model
git commit -m "feat: add multi-key credential pool"
```

### Task 13: Implement Admission, Budgets, and Provider Feedback

**Files:**
- Create: `crates/runtime/forge-model/src/admission.rs`
- Create: `crates/runtime/forge-model/src/budget.rs`
- Create: `crates/runtime/forge-model/src/billing.rs`
- Create: `crates/runtime/forge-model/tests/admission.rs`
- Create: `crates/runtime/forge-model/tests/billing.rs`
- Modify: `crates/runtime/forge-model/src/usage.rs`
- Modify: `crates/runtime/forge-model/src/lib.rs`

**Interfaces:**
- Produces: `AdmissionController`, `AdmissionContext`, `AdmissionLease`, `AdmissionDecision`.
- Produces: `InMemoryAdmissionController`.
- Produces: `BudgetLedger`, `BudgetRequest`, `BudgetLease`.
- Consumes: `RateLimitPolicy { scope, requests_per_minute, tokens_per_minute, max_concurrency }`.
- Produces a deterministic `MemoryBudgetLedger` for multi-controller tests.
- Produces: `BillingScheme::{estimate, settle}` for tokens/image/second/character/hybrid.
- Supports local RPM/TPM/concurrency and shared hard budget/quota checks.
- Consumes normalized `ProviderFeedback` from Task 4.

- [ ] **Step 1: Write failing admission tests**

Assert:

- two controllers sharing one fake `BudgetLedger` cannot overspend a tenant budget;
- over-budget rejects before `invoke`;
- concurrent limit releases on success, error, timeout, and cancellation;
- `Retry-After` creates cooldown;
- provider remaining/reset headers update the window;
- token, image, second, character and hybrid billing schemes produce exact costs;
- missing BillingScheme/usage units return `AI_UNPRICED_OPERATION`;
- custom controller composition preserves order;
- denied admission returns a stable code.

- [ ] **Step 2: Run RED**

Run:  
`cargo test -p forge-model --test admission -v`  
`cargo test -p forge-model --test billing -v`  
Expected: FAIL.

- [ ] **Step 3: Implement controller and reservations**

Use monotonic clocks only. `InMemoryAdmissionController` owns per-process
RPM/TPM/concurrency only. Hard budgets/quotas go through the shared
`BudgetLedger`; no local implementation may claim global cost enforcement.
No unimplemented sidecar backend configuration is added in this task.

- [ ] **Step 4: Verify**

Run:  
`cargo test -p forge-model --test admission -v`  
`cargo test -p forge-model --test billing -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/runtime/forge-model
git commit -m "feat: add AI admission and budget controls"
```

### Task 14: Build the Gateway Executor

**Files:**
- Rewrite: `crates/runtime/forge-model/src/executor.rs`
- Rewrite: `crates/runtime/forge-model/src/usage.rs`
- Create: `crates/runtime/forge-model/src/persistence.rs`
- Create: `crates/runtime/forge-model/tests/execute.rs`
- Modify: `crates/runtime/forge-model/src/lib.rs`

**Interfaces:**
- Implements: `forge_module_ai_api::AiGateway`.
- Consumes: `ControlPlaneSnapshot`, `RouteResolver`, `PromptCompiler`, `CredentialPool`, `AdmissionController`, `BudgetLedger`, `BillingScheme`, `AdapterRegistry`.
- Produces: `ModelGatewayBuilder`.
- Produces: `InvocationSink::{start, record_attempt, finish}`.
- Produces: `InvocationStart { invocation_id, request_id, route, operation, control_plane_version, route_version, prompt_snapshot }`.
- Produces: `AttemptRecord { deployment_id, credential_id, admission_scope, admission_decision, rate_delayed_ms, status, error_code, latency_ms }`.
- Produces: `MediaJobSink::{create, update, get}`.
- Produces memory test implementations for all sinks and the budget ledger.

- [ ] **Step 1: Write failing execution tests**

Tests must prove:

- one logical invocation persists one Invocation and ordered Attempts;
- every Invocation records the exact `control_plane_version`;
- a recording admission controller proves connection-level acquire precedes
  credential selection and credential-level acquire follows it;
- primary 429 cools the credential and tries another key for the same Deployment;
- all keys cooling moves to the next eligible target;
- tool capability mismatch never reaches an Adapter;
- timeout is retried within bounds;
- non-retryable 400 fails immediately;
- network failure after dispatch records `outcome_unknown`;
- cancellation releases admission and records `AI_CANCELLED`;
- cost settlement uses actual usage.
- rate-delayed calls record `rate_delayed_ms`, admission scope and decision.
- `poll_media` rejects a handle restored under another tenant/route;
- `open_realtime` uses the resolved Route and credential policy.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-model --test execute -v`  
Expected: FAIL.

- [ ] **Step 3: Implement the single invoke pipeline**

The executor must pin one `ControlPlaneSnapshot`, then snapshot the resolved
Route, compiled Prompt, merged params, deadline and idempotency key before the
first provider request. Acquire order is: tenant hard budget → connection
admission → select credential → deployment/credential admission → adapter.
All convenience methods call this executor. Persistence is injected through the
sink traits so Task 14 is testable before PostgreSQL storage exists. The executor
has no business UoW handle and never starts provider I/O inside a caller
transaction.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-model --test execute -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/runtime/forge-model
git commit -m "feat: execute AI routes with fallback and ledgers"
```

### Task 15: Add Control Plane Persistence

**Files:**
- Create: `crates/modules/forge-module-ai/Cargo.toml`
- Create: `crates/modules/forge-module-ai/src/lib.rs`
- Create: `crates/modules/forge-module-ai/src/schema.rs`
- Create: `crates/modules/forge-module-ai/src/store.rs`
- Create: `crates/modules/forge-module-ai/src/seed.rs`
- Test: `crates/modules/forge-module-ai/tests/store.rs`
- Test: `crates/modules/forge-module-ai/tests/bootstrap_seed.rs`

**Interfaces:**
- Produces PostgreSQL stores for connections, credentials, deployments,
  routes, prompts, media jobs, invocations, attempts, rate-limit policies,
  budget policies, budget windows and conformance.
- Produces: `ControlPlaneStore::load_candidate() -> ControlPlaneCandidate` for
  immutable snapshot assembly.
- Produces: `AiBootstrapSeed { id, version, connections, deployments, routes, prompts, rate_limit_policies, budget_policies }`.
- Produces: `apply_if_control_plane_empty(seed) -> SeedReport`.
- Implements: `forge_model::InvocationSink`, `MediaJobSink`, and
  `BudgetLedger` with PostgreSQL stores.

- [ ] **Step 1: Write failing store tests**

Use a disposable PostgreSQL database. Assert:

- Route/model/connection/rate-policy/budget-policy optimistic versions reject stale writes;
- duplicate credential labels in one connection are rejected;
- prompts cannot update after publish;
- invocation + attempts are committed atomically;
- a candidate snapshot is assembled and validated before publishing one new
  control-plane version;
- two processes sharing a budget row cannot over-reserve the same tenant budget;
- token/image/second/character/hybrid billing snapshots round-trip without
  lossy generic JSON;
- media job handles persist across process restart and remain tenant-bound;
- tenant-scoped Route selection is isolated;
- fresh schema neither creates nor references `forge_ai_policy`.
- bootstrap seed applies only to an empty control plane and is idempotent;
- seed contains no secret and fails when a referenced secret is missing only at use/probe time.

- [ ] **Step 2: Run RED**

Run:  
`cargo test -p forge-module-ai --test store -v`  
`cargo test -p forge-module-ai --test bootstrap_seed -v`  
Expected: FAIL, or SKIP with explicit `DATABASE_URL` missing until the PG fixture is configured.

- [ ] **Step 3: Implement migrations and stores**

Create the crate skeleton so the test command is valid, then use namespaced
MigrationContribution fragments. The crate depends on `forge-secret` and keeps
secrets as `SecretRef::{Vault,Env}`.
Store flexible capability/price structures as schema-versioned JSONB with serde
validation, but BillingScheme must deserialize into the typed enum before use.
Implement `PgBudgetLedger` using atomic row locks/conditional updates so
multi-instance hard budgets remain authoritative. Do not add legacy policy
import, Purpose mapping, dual-read or compatibility aliases. Bootstrap data is
code-owned, versioned and idempotent.

- [ ] **Step 4: Verify**

Run: `$env:DATABASE_URL='postgres://...'; cargo test -p forge-module-ai --test store --test bootstrap_seed -v`  
Expected: PASS with a disposable database.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-ai
git commit -m "feat: persist AI gateway configuration and ledgers"
```

### Task 16: Create the AI Module and Contributions

**Files:**
- Create: `crates/modules/forge-module-ai/src/catalog.rs`
- Create: `crates/modules/forge-module-ai/tests/module.rs`
- Modify: `crates/modules/forge-module-ai/Cargo.toml`
- Modify: `crates/modules/forge-module-ai/src/lib.rs`
- Modify: `modules.toml`
- Modify: `Cargo.toml`
- Create: `bundles/ai.bundle.toml`
- Modify: `apps/forge-admin/server/Cargo.toml`

**Interfaces:**
- Produces: Module id `forge.module.ai`, package `forge-module-ai`.
- Provides Seam: `ai.model_gateway`.
- Requires Seam: `platform.secrets`.
- Contributes migration, menu, permissions, protected routes, Admin resources,
  resource providers and any AI capability bindings.

- [ ] **Step 1: Write failing Module tests**

Assert descriptor id/seams, menu ownership, permission codes, migration owner,
Admin resource ids/actions/scopes, Credential's absence from generic CRUD,
feature-off stripping, and the absence of host free-function build bypasses.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-ai --test module -v`  
Expected: FAIL.

- [ ] **Step 3: Implement Contributions**

Move AI menus and permissions out of `forge-module-integrations`. Add an optional
`module-ai` Cargo feature and `ai` bundle. `assistant` may depend on
`module-ai`, but the gateway Module must be usable without Assistant.

Menu component keys are exactly:
`system.infra.ai.overview`, `system.infra.ai.connections`,
`system.infra.ai.models`, `system.infra.ai.routes`,
`system.infra.ai.prompts`, `system.infra.ai.invocations`,
`system.infra.ai.usage`.

Contribute the exact Admin resource matrix from the spec:

- `ai_connection`: create/read/update/delete/test;
- `ai_model`: create/read/update/delete/test/discover/conformance;
- `ai_route`: create/read/update/delete/resolve;
- `ai_rate_limit_policy`: create/read/update/delete;
- `ai_budget_policy`: create/read/update/delete;
- `ai_prompt`: create/read/update/publish/archive/preview;
- `ai_invocation` and `ai_usage`: read/list only.

Credential writes stay on dedicated HTTP endpoints and never become an
AdminResource CRUD resource.

The generated module registry is never hand-edited; update `modules.toml` and
run the repository generator.

- [ ] **Step 4: Verify**

Run:  
`node scripts/generate-module-registry.mjs`  
`cargo test -p forge-module-ai --test module -v`  
`powershell -File scripts/check-strip-matrix.ps1`  
Expected: PASS and generated registry drift-free.

- [ ] **Step 5: Commit**

```powershell
git add Cargo.toml modules.toml bundles/ai.bundle.toml crates/modules/forge-module-ai apps/forge-admin/server/Cargo.toml apps/forge-admin/server/src/module_registry.generated.rs
git commit -m "feat: add first-class AI gateway module"
```

### Task 17: Add Typed Host Wiring and Module Admin HTTP

**Files:**
- Create: `crates/modules/forge-module-ai/src/routes.rs`
- Modify: `apps/forge-admin/server/src/host_services.rs`
- Modify: `apps/forge-admin/server/src/module_builds.rs`
- Modify: `apps/forge-admin/server/src/wiring/ai.rs`
- Modify: `apps/forge-admin/server/src/wiring/mod.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs`
- Modify: `apps/forge-admin/server/src/openapi/ops/ai.rs`
- Test: `crates/modules/forge-module-ai/tests/admin_http.rs`
- Test: `apps/forge-admin/server/tests/ai_host_contract.rs`

**Interfaces:**
- Produces: `AiModuleBuildInput { executor, secret_store, gateway_runtime, audit }`.
- Produces: typed `SharedAiGateway` slot in `HostServices`.
- Provides all Admin routes listed in the spec through Module
  `RouterContribution`.
- Produces `GET /admin/ai/overview`, connection/credential/model/route/prompt/
  invocation/usage endpoints.

- [ ] **Step 1: Write failing HTTP and host tests**

Assert route ownership, permission denial, secret masking, audit on write/test/
publish, tenant isolation, rate-policy/budget-policy CRUD, and feature-off
absence. Assert the new Module route tree owns `/admin/ai/*`; no old Admin route
remains mounted.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-module-ai --test admin_http -v && cargo test -p forge-admin-server --test ai_host_contract -v`  
Expected: FAIL.

- [ ] **Step 3: Implement typed state and handlers**

Handlers use concrete `State`/`FromRef`. Tests and writes never return secrets.
Testing an endpoint reports authentication/model/generation check details
separately. No host `Inject` or TypeId lookup. Do not add a compatibility
function, alias or dual path. The old Assistant consumer is replaced in the
same cutover task before this plan is considered complete. Credential write
validates and stores the secret through `SecretStore` before committing
metadata, and reports only set/clear field names to audit.

- [ ] **Step 4: Verify**

Run:  
`cargo test -p forge-module-ai --test admin_http -v`  
`cargo test -p forge-admin-server --test ai_host_contract -v`  
`powershell -File scripts/check-dep-edges.ps1`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add crates/modules/forge-module-ai apps/forge-admin/server
git commit -m "feat: mount AI admin routes through module contributions"
```

### Task 18: Cut Assistant and Runs Over to `AiGateway`

**Files:**
- Modify: `crates/runtime/forge-assistant/src/model_loop.rs`
- Modify: `crates/runtime/forge-assistant/tests/model_gateway.rs`
- Modify: `apps/forge-admin/server/src/wiring/ai.rs`
- Modify: `apps/forge-admin/server/src/wiring/ai_runs.rs`
- Modify: `apps/forge-admin/server/src/wiring/ai_kb.rs`
- Test: `crates/runtime/forge-assistant/tests/gateway_route.rs`

- [ ] **Step 1: Write failing consumer tests**

Assert the assistant calls a configured RouteKey such as
`assistant.operator.chat`; product code never names an upstream model. Assert a
missing Route fails closed and does not fall back to a raw provider URL.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-assistant --test gateway_route -v`  
Expected: FAIL.

- [ ] **Step 3: Replace direct model/provider access**

Assistant chat, tool loop, KB embeddings and durable run steps consume the same
`SharedAiGateway`. Remove `Purpose` calls and any direct provider construction
from these consumers. Keep old files temporarily only while this task's tests
are red/green; do not add aliases, adapters or compatibility wrappers.

- [ ] **Step 4: Verify**

Run:  
`cargo test -p forge-assistant --test gateway_route --test model_gateway -v`  
`cargo check -p forge-admin-server --features assistant,agent-run,module-ai`  
Expected: PASS with consumers using `SharedAiGateway`.

- [ ] **Step 5: Commit**

```powershell
git add crates/runtime/forge-assistant apps/forge-admin/server
git commit -m "refactor: route assistant and runs through AI gateway"
```

### Task 19: Remove the Old AI Runtime Path

**Files:**
- Modify: `apps/forge-admin/server/src/http/mod.rs`
- Modify: `apps/forge-admin/server/src/lib.rs`
- Modify: `apps/forge-admin/profile.toml`
- Modify: `crates/runtime/forge-model/Cargo.toml`
- Create: `scripts/check-ai-cutover.mjs`
- Delete: `crates/runtime/forge-model/src/config.rs`
- Delete: `crates/runtime/forge-model/src/openai_compat.rs`
- Delete: `crates/runtime/forge-model/src/provider.rs`
- Delete: `crates/runtime/forge-model/src/registry.rs`
- Delete: `crates/runtime/forge-model/src/router.rs`
- Delete: `crates/runtime/forge-model/tests/config.rs`
- Delete: `crates/runtime/forge-model/tests/fallback.rs`
- Delete: `crates/runtime/forge-model/tests/gateway.rs`
- Delete: `crates/runtime/forge-model/tests/provider.rs`
- Delete: `crates/runtime/forge-model/tests/router.rs`
- Delete: `crates/runtime/forge-model/tests/usage.rs`
- Delete: `apps/forge-admin/server/src/ai_policy.rs`
- Delete: `apps/forge-admin/server/src/http/ai_policy.rs`
- Delete: `apps/forge-admin/server/src/wiring/ai_gateway.rs`

**Interfaces:**
- Removes the old `Purpose`, `CompletionRequest`, `OpenAiCompatProvider`, old
  model registry, old router and old policy store.
- Leaves exactly one runtime path through `forge_module_ai_api::AiGateway`.

- [ ] **Step 1: Write the failing cutover gate**

```powershell
node scripts/check-ai-cutover.mjs
```

The gate fails on `Purpose`, `CompletionRequest`, `OpenAiCompatProvider`,
`build_ai_policy`, `ai_gateway`, `ai_policy`, old Profile keys or old AI files.

- [ ] **Step 2: Run RED**

Run: `node scripts/check-ai-cutover.mjs`  
Expected: FAIL because the old symbols/files still exist.

- [ ] **Step 3: Delete the old path and reduce Profile**

Delete listed files, remove module declarations/exports and reduce `[ai]` to:

```toml
[ai]
enabled = true
bootstrap_seed = "default"
```

- [ ] **Step 4: Verify**

Run:  
`cargo check -p forge-admin-server --features assistant,agent-run,module-ai`  
`node scripts/check-ai-cutover.mjs`  
Expected: both commands PASS.

- [ ] **Step 5: Commit**

```powershell
git add scripts/check-ai-cutover.mjs crates/runtime/forge-model apps/forge-admin/server apps/forge-admin/profile.toml
git commit -m "refactor: remove old AI runtime path"
```

### Task 20: Build the AI Frontend Data Foundation and Pages Shell

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/ai/api.ts`
- Rewrite: `apps/forge-admin/web/src/admin/modules/ai/types.ts`
- Create: `apps/forge-admin/web/src/admin/modules/ai/OverviewPage.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/ai/index.ts`
- Modify: `apps/forge-admin/web/src/pages/ai.tsx`
- Modify: `apps/forge-admin/web/src/admin/query/keys.ts`
- Modify: `apps/forge-admin/web/src/registry.tsx`
- Modify: `apps/forge-admin/web/src/shell/page-archetypes.ts`
- Delete: `apps/forge-admin/web/src/admin/modules/ai/ProvidersPage.tsx`
- Delete: `apps/forge-admin/web/src/admin/modules/ai/ModelsPage.tsx`
- Delete: `apps/forge-admin/web/src/admin/modules/ai/RoutingPage.tsx`
- Delete: `apps/forge-admin/web/src/admin/modules/ai/useAiPolicy.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`
- Test: `apps/forge-admin/web/tests/admin/ai-query.test.ts`
- Test: `apps/forge-admin/web/tests/pages/ai-overview.test.tsx`

**Interfaces:**
- Produces typed UI DTOs matching Admin HTTP.
- Produces `adminQueryKeys.ai` for connections, connection detail, credentials,
  models, routes, rate-limit policies, budget policies, prompts, prompt
  versions, invocations and usage.
- Produces the AI overview and navigation shell.

- [ ] **Step 1: Write failing query/page tests**

Assert every filter enters the query key, mutations invalidate the smallest
relevant key, stale responses cannot overwrite a newer filter, and the overview
shows configured/unconfigured states without secret material.

- [ ] **Step 2: Run RED**

Run: `pnpm --filter forge-admin-web test -- ai-query ai-overview`  
Expected: FAIL.

- [ ] **Step 3: Implement API, keys and shell**

Use `useQuery`/`useMutation` directly or `useAsyncResource` where it does not hide
invalidations. Do not create a second resource cache. `registry.tsx` is generated
from the Admin schema; run
`pnpm --filter forge-admin-web generate:admin-spec` rather than editing it
manually.

- [ ] **Step 4: Verify**

Run: `pnpm --filter forge-admin-web test -- ai-query ai-overview && pnpm --filter forge-admin-web typecheck`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web/src/admin/modules/ai apps/forge-admin/web/src/admin/query/keys.ts apps/forge-admin/web/src/registry.tsx apps/forge-admin/web/src/admin/shell/i18n apps/forge-admin/web/tests
git commit -m "feat: add AI admin query foundation"
```

### Task 21: Build Connections, Credential Pool, and Models UI

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/ai/ConnectionsPage.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/ai/CredentialPool.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/ai/ModelsPage.tsx`
- Create: `apps/forge-admin/web/tests/pages/ai-connections.test.tsx`
- Create: `apps/forge-admin/web/tests/pages/ai-models.test.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`

**Interfaces:**
- Preset quick-connect emits a Connection draft; it does not auto-create enabled
  models.
- Credential Pool supports add/rotate/disable/test and displays only configured
  presence/status, cooldown and recent rate-limit reason.
- Connection view shows effective Preset rate-limit defaults and explicit
  overrides without duplicating provider-specific forms.
- Connection/Deployment drawers create/edit `RateLimitPolicy` through
  `adminQueryKeys.ai.rateLimitPolicies`.
- Model editor supports one Operation per Deployment, with its adapter,
  endpoint, capabilities, BillingScheme, defaults, limits and conformance.

- [ ] **Step 1: Write failing UI tests**

Assert:

- no secret value is rendered after save;
- duplicate credential label is rejected;
- rotate keeps old value hidden;
- effective rate-limit defaults/overrides and cooldown are visible;
- creating/editing a RateLimitPolicy invalidates connection and policy queries;
- model alias and upstream model are separate fields;
- saving a Deployment stores exactly one Operation; switching kind creates a
  new Deployment and never persists an Operation map;
- token/image/second/character/hybrid billing fields are mutually exclusive;
- disabled/unsupported Operation options are not offered;
- Preset-only custom/media deployments show Config/Conformance status, never Ready;
- discovery creates drafts only.

- [ ] **Step 2: Run RED**

Run: `pnpm --filter forge-admin-web test -- ai-connections ai-models`  
Expected: FAIL.

- [ ] **Step 3: Implement using the project dialog/table conventions**

Use `Modal` for short forms and `Drawer` for model/operation editing. Confirm
danger actions with the action word. Follow `DIALOG_WIDTHS`.

- [ ] **Step 4: Verify**

Run: `pnpm --filter forge-admin-web test -- ai-connections ai-models && pnpm --filter forge-admin-web lint`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web
git commit -m "feat: add AI provider credential and model UI"
```

### Task 22: Build Route and Prompt UI

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/ai/RoutesPage.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/ai/PromptsPage.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/ai/RouteResolvePreview.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/ai/PromptVersionEditor.tsx`
- Create: `apps/forge-admin/web/tests/pages/ai-routes.test.tsx`
- Create: `apps/forge-admin/web/tests/pages/ai-prompts.test.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`

**Interfaces:**
- Route page edits RouteKey, owner, Operation, ordered targets, requirements,
  prompt binding, overrides and admission policy.
- Route drawer selects/creates `BudgetPolicy` without a duplicate budgets page.
- Prompt page edits drafts, publishes immutable versions, previews rendering and
  shows Route bindings.

- [ ] **Step 1: Write failing route/prompt tests**

Assert:

- invalid RouteKey fails client-side and server-side;
- duplicate/disabled targets are rejected;
- resolve preview distinguishes capability failure from credential cooldown;
- missing prompt variables fail before model test;
- published prompt fields are read-only;
- publish requires explicit permission and confirmation.
- budget policy create/update invalidates route and budget-policy queries;

- [ ] **Step 2: Run RED**

Run: `pnpm --filter forge-admin-web test -- ai-routes ai-prompts`  
Expected: FAIL.

- [ ] **Step 3: Implement the pages**

Target ordering uses explicit move controls, not drag-only interaction. Prompt
diff and preview must be keyboard accessible and localized.

- [ ] **Step 4: Verify**

Run: `pnpm --filter forge-admin-web test -- ai-routes ai-prompts && pnpm --filter forge-admin-web typecheck`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web
git commit -m "feat: add AI route and prompt management"
```

### Task 23: Build Invocation and Usage UI

**Files:**
- Create: `apps/forge-admin/web/src/admin/modules/ai/InvocationsPage.tsx`
- Create: `apps/forge-admin/web/src/admin/modules/ai/UsagePage.tsx`
- Create: `apps/forge-admin/web/tests/pages/ai-invocations.test.tsx`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/zh-CN.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/en-US.ts`

**Interfaces:**
- Invocation list filters: tenant, route, operation, provider, deployment,
  status, outcome unknown, time range.
- Detail shows control-plane version, ordered Attempts, admission decision,
  rate-delayed time and redacted error metadata.
- Usage groups cost/tokens/media units by route, model, provider and day.

- [ ] **Step 1: Write failing tests**

Assert all filters enter query keys, pagination and sort survive tab restore,
secret-like fields are absent, outcome unknown is visually distinct, and usage
does not double-count invocation and attempts; rate-delayed/admission fields are
rendered without exposing raw provider headers.

- [ ] **Step 2: Run RED**

Run: `pnpm --filter forge-admin-web test -- ai-invocations`  
Expected: FAIL.

- [ ] **Step 3: Implement list/detail and usage charts**

Reuse existing table/list-views and chart conventions. Do not add a second chart
or querying library.

- [ ] **Step 4: Verify**

Run: `pnpm --filter forge-admin-web test -- ai-invocations && pnpm --filter forge-admin-web build`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/web
git commit -m "feat: add AI invocation and usage UI"
```

### Task 24: Add Provider Conformance Fixtures

**Files:**
- Create: `scripts/model-conformance/run.mjs`
- Create: `scripts/model-conformance/fixtures/routes.json`
- Modify: `scripts/model-eval/run.mjs`

**Interfaces:**
- Conformance script supports `--dry-run`, `--route <key>` and `--status`.
- Dry-run validates fixtures for each built-in Adapter and Operation.
- Live run produces machine-readable evidence without secrets.
- `--status` reports `Ready`, `Conformance required`, `Contract first`, `Config only`.

- [ ] **Step 1: Write failing conformance fixtures**

Fixtures cover:

- all three chat protocols;
- tools, JSON Schema, streaming terminal usage;
- rate-limit header mapping;
- auth/quota/429/5xx/timeout/malformed response;
- embedding/rerank/translation;
- image/STT/TTS/realtime/video status and asynchronous job mapping;
- token/image/second/character/hybrid billing units.

- [ ] **Step 2: Run RED**

Run: `node scripts/model-conformance/run.mjs --dry-run`  
Expected: FAIL.

- [ ] **Step 3: Implement conformance fixtures**

Fixtures must be deterministic, provider-secret-free and shared by CI and the
Admin conformance action.

- [ ] **Step 4: Verify**

Run:  
`node scripts/model-conformance/run.mjs --dry-run`  
`node scripts/model-eval/run.mjs --dry-run`  
Expected: PASS. Record unavailable live-provider checks explicitly.

- [ ] **Step 5: Commit**

```powershell
git add scripts
git commit -m "test: add AI provider conformance fixtures"
```

### Task 25: Add End-to-End and Strip Evidence

**Files:**
- Test: `apps/forge-admin/server/tests/ai_strip_matrix.rs`
- Test: `apps/forge-admin/server/tests/ai_e2e.rs`

- [ ] **Step 1: Write failing E2E/strip tests**

Tests cover:

- OpenAI Chat primary → Anthropic Messages fallback;
- multiple keys with one cooling key;
- connection cap before key selection and credential cap after it;
- two instances sharing one hard budget;
- stable control-plane version during config publish;
- tool-use and context eligibility;
- translation segment/glossary round trip;
- prompt publish immutability;
- invocation/attempt ledger, billing and unpriced rejection;
- business transaction commits before provider I/O;
- embedding, accepted media resumed after restart and one realtime session;
- feature-off build with no AI routes/tables.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test ai_strip_matrix --test ai_e2e -v`  
Expected: FAIL.

- [ ] **Step 3: Implement E2E/strip fixtures**

Use the same control-plane snapshot and gateway path as production; no test-only
second registry or policy bypass.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-admin-server --test ai_strip_matrix --test ai_e2e -v`  
Expected: PASS.

- [ ] **Step 5: Commit**

```powershell
git add apps/forge-admin/server/tests
git commit -m "test: add AI end-to-end and strip evidence"
```

### Task 26: Finish Documentation and Release Gates

**Files:**
- Create: `docs/ops/AI-MODEL-GATEWAY.md`
- Modify: `docs/AI-PLATFORM.md`
- Modify: `docs/CONFIGURATION.md`
- Modify: `docs/TESTING.md`
- Modify: `docs/TROUBLESHOOTING.md`
- Modify: `docs/STANDARDS.md`
- Modify: `docs/MODULE-AUTHORING.md`
- Modify: `docs/PLATFORM-CONTRACTS.md`
- Modify: `deploy/README.md` only if the existing broken generated-index link must be updated
- Modify: `CHANGELOG.md`

**Interfaces:**
- Docs describe RouteKey, snapshot versioning, Provider Preset/Adapter boundary,
  rate ordering, shared hard budgets, billing, prompt lifecycle, seed behavior,
  V1 capability status and clean cutover.
- No documentation describes removed Purpose, old policy JSON or compatibility.

- [ ] **Step 1: Write the failing docs check**

Run: `node scripts/check-docs-links.mjs`  
Expected: FAIL on the existing missing `scripts/kb/out/index.json` link before
the documentation task resolves or removes that link.

- [ ] **Step 2: Update documentation and operational runbook**

Document empty-DB seed behavior, control-plane version publication, credential
rotation, rate/budget editing, BillingScheme, stream/realtime/media semantics,
retention and V1 status.

- [ ] **Step 3: Run full verification**

Run:  
`cargo test -p forge-secret -p forge-module-ai-api -p forge-model -p forge-model-providers -p forge-module-ai`  
`cargo test -p forge-admin-server --test ai_strip_matrix --test ai_e2e -v`  
`node scripts/model-conformance/run.mjs --dry-run`  
`node scripts/model-eval/run.mjs --dry-run`  
`pnpm --filter forge-admin-web lint typecheck test build`  
`powershell -File scripts/check-standards.ps1`  
`powershell -File scripts/check-dep-edges.ps1`  
`node scripts/check-admin-frontends.mjs`  
`powershell -File scripts/check-strip-matrix.ps1`  
`node scripts/check-docs-links.mjs`  
`node scripts/check-ai-cutover.mjs`  
Expected: all PASS, including the clean-cutover gate.

- [ ] **Step 4: Review final docs**

Confirm the Spec, Plan, runbook and installed docs all state:

- one Deployment = one Operation;
- `stream()` owns streaming;
- Connection admission precedes key selection;
- hard budgets use PostgreSQL;
- V1 media status is honest;
- no compatibility path exists.

- [ ] **Step 5: Commit**

```powershell
git add docs deploy/README.md CHANGELOG.md
git commit -m "docs: complete AI gateway operations and release gates"
```

## Final Review Checklist

- [ ] Every business consumer uses `invoke`, `open_realtime`, or `poll_media`
  through the same `AiGateway`; request/response calls always carry a RouteKey.
- [ ] Invocation uses `ModelInvocation { route, request }`; CallContext has no RouteKey.
- [ ] Realtime uses `open_realtime`; accepted media uses tenant-bound `poll_media`.
- [ ] Realtime route is carried by `RealtimeInvocation`, not `CallContext` or Adapter.
- [ ] Streaming uses `AiGateway::stream`; requests carry no second streaming flag.
- [ ] No new code references the old `Purpose` enum.
- [ ] No legacy policy JSON reader, alias, dual-read/dual-write or compatibility shim remains.
- [ ] No host wiring owns AI menus, permissions, migrations or Admin routes.
- [ ] Provider Connection and Model Deployment are separate records.
- [ ] Multiple Credentials work for one Provider Connection.
- [ ] Each Deployment stores exactly one Operation, endpoint and capability set.
- [ ] Control-plane snapshots switch atomically and invocations store the exact version.
- [ ] Bootstrap seed is code-owned, versioned and applies only to an empty control plane.
- [ ] Prompt publish is immutable and invocation stores exact version/hash.
- [ ] Tool/JSON/modality/context eligibility is preflight-only.
- [ ] Rate-limit and budget denials happen before provider I/O.
- [ ] Connection admission runs before key selection; credential admission runs after it.
- [ ] Hard budgets use shared PostgreSQL; local admission is per-process only.
- [ ] No unimplemented rate-limit backend or silent fallback configuration exists.
- [ ] RateLimitPolicy and BudgetPolicy have explicit Admin CRUD and drawer entry points.
- [ ] BillingScheme is typed and missing pricing/usage fails closed.
- [ ] Provider I/O never runs inside a business transaction.
- [ ] `outcome_unknown` is recorded and unsafe replay is blocked.
- [ ] Secrets never appear in results, errors, logs, traces, usage or UI.
- [ ] AI depends on `platform.secrets`, not the complete Integrations Module.
- [ ] Feature-off build strips routes, migrations, dependencies and UI.
- [ ] V1 status marks Realtime/Video Contract first until live conformance passes.
- [ ] Documentation and operational runbook are updated.

