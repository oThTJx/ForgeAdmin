> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# AI Assistant Runtime Completion Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the current one-tool assistant loop with a durable, multi-turn
Agent Runtime that executes strict Capability contracts through the unified
Rust model gateway and supports approval, reconnect, cancel, audit, and restart.

**Architecture:** Reuse `forge-agent::AgentRunState`, `AiGateway`, the Capability
catalog, `PgAgentRunStore`, and the existing approval/ledger primitives. Turn
state changes into a pure Rust `Transition → Effect` reducer, with the driver
executing effects and PostgreSQL checkpoints. Extend Capability metadata with
strict JSON Schema documents and trusted tenant context. Persist one interactive
run and an append-only event stream per chat turn. Keep `forge-run` for
long-lived business workflows and do not import LangChain/LangGraph or a clone.

**Tech Stack:** Rust 1.88, Tokio, Axum, SQLx/PostgreSQL, `jsonschema 0.65`
(HTTP/file resolution disabled), `forge-module-ai-api`, `forge-agent`,
`forge-assistant`, React, TanStack Query.

**Spec:** `docs/superpowers/specs/2026-12-09-ai-assistant-runtime-completion-design.md`

## Honest status (post cutover review)

**Workspace re-audit (2026-12-09):** several earlier P0 findings were already
fixed in-tree (`StoreEventSink` + `project_event`, driver outbox claim,
`with_audit`, independent-review permission + self-approve deny, resume
metadata permissions + fencing/renew, cancel NOTIFY). Remaining gaps below.

Still open:

- Task 12: remaining matrix ids beyond the executable `matrix_case_*` subset
  (13 cases via `--execute`).
- Backup-restore deletion reapplication still requires a release rehearsal;
  the content-free tombstone schema and store-level deletion path are present.

Recently closed: production `PgAssistantAgentStore` now implements the injected
durable `ModelAttemptStore`; trusted tool context fails closed; initial
thread/run/event creation is atomic; PG retention preserves tenant scope and
writes a content-free tombstone; reconcile/abandon require review permission;
test fixtures no longer ship in production source; full formatting and
workspace-wide Clippy are clean. Pg store + tools + audit, SSE, host recovery/LISTEN,
`accept_turn` async drive, strict `tool_call_key`, AgentStep cutover, CI
drop of `forge-agent-rig`, expanded executable smoke matrix (13 ids),
PG `pg_agent_store` round-trip with `FORGE_DATABASE_URL`, HTTP accept tests
aligned to async `awaiting_model` + poll-to-done, Task 13 focused gates.

## Global Constraints

- Vocabulary stays Module / Bundle / Profile / Seam / Contribution. Capability
  remains Contribution-carried subordinate metadata; Tool is a ProjectionKind.
- All model I/O goes through `forge-module-ai-api::AiGateway` and a RouteKey.
- Axum owns HTTP matching; no linear route dispatcher.
- Typed host services only; no TypeId/DI locator.
- TanStack Query owns page-resource caching; do not add a second cache.
- One interactive state machine: `forge-agent::AgentRunState`.
- No LangChain/LangGraph/Rust-clone dependency in the Agent path. State, transition, effect, checkpoint and recovery are native Rust contracts.
- Transitions are pure typed reducers; the driver executes effects and never invents the next state.
- Interactive chat uses `forge-agent-postgres`; do not turn chat into a
  `forge-run` business workflow.
- No model-chosen tenant, actor, policy, SQL, or schema.
- No handler side effect before permission, approval, schema, idempotency, and
  ledger checks.
- `jsonschema` is configured with `default-features = false`; schemas are
  local/in-memory and never fetch remote `$ref` documents.
- Empty tool allowlist means no tools.
- No compatibility alias for `/admin/assistant/chat` after the frontend cutover.
- This is a development-stage clean cutover: no dual Agent loop, no old table
  reader, no legacy tool origin, no migration shim.
- Follow design §2.3 Consistency Resolutions: `ToolSchema.fingerprint` shape;
  missing provider call ids fail closed (no server-invented durable ids); one
  leased `drive()` owns outbox claim/execute; approval only CAS + `NOTIFY
  assistant_run_wake`; Tasks 9–11 are one merge unit; assistant tools use
  `invoke_capability_tool` (durable `/admin/runs` uses RunKind executors);
  destructive tools without independent-review path fail preflight.
- Shared RFC 8785 hashing lives only in
  `forge_contracts::canonical::canonical_json_sha256`; no per-crate variants.
- Do not commit unless the user explicitly asks.

## Review Focus

- A model returns several calls with mixed read/write effects: all results must
  return with matching IDs and writes must pause before execution.
- A client reloads while a call is awaiting approval: approval must remain
  available from the server and no arguments may come from the client.
- A tenant B user guesses tenant A's run id: the request must fail before run
  data or event data is returned.
- A Capability schema changes while a run is paused: resume must fail closed
  rather than executing old arguments under new semantics.
- Tool output contains prompt-injection text: it must remain a tool message and
  cannot alter system instructions or approval rules.
- A transition is invalid for the current state: it must fail without mutation,
  not be silently ignored or coerced by the driver.

Each condition above is pinned by a test in the task that owns the behavior.

## Execution Order

Task numbers identify independently reviewable work, not the order of first
execution. Implement in this order:

```text
2 → 4 → 3 → 5 → 6 → 7 → 8 → (9 + 10 + 11) → 1 → 12 → 13
```

Task 1 (streaming gateway governance) is an independent gateway track and may be
developed in parallel, but it does not block proving the non-streaming Agent
protocol with fake model/tools. Do not start HTTP/UI integration before Tasks 2–8
pass together. **Tasks 9, 10, and 11 land as one merge unit** (old engine
deletion + new HTTP/SSE + Admin UI). Merging any one without the others is a
failed cutover. Task 9 may use `ModelGateway::complete` until Task 1 activates
`stream_complete`; do not block the cutover merge on streaming governance.

## File Map

| Path | Responsibility |
|---|---|
| `crates/runtime/forge-model/src/gateway.rs` | Shared invoke/stream admission, fallback, budget, invocation and cost pipeline |
| `crates/contracts/forge-contracts/src/capability/{descriptor,schema,binding}.rs` | Description, embedded schema document, trusted invoke context |
| `crates/contracts/forge-contracts/src/agent/{model,run_state}/*` | Tool-call-preserving messages and run format v2 |
| `crates/runtime/forge-agent/src/capability_tool.rs` | Strict Capability invocation and validation |
| `crates/runtime/forge-assistant/src/tool_source.rs` | Source-neutral Capability/docs/MCP tool projection |
| `crates/runtime/forge-agent/src/driver.rs` | Generic async model/tool/approval driver |
| `crates/runtime/forge-agent/src/transition.rs` | Pure typed state-transition reducer |
| `crates/runtime/forge-agent/src/effect.rs` | Explicit `CallModel` / `ExecuteTool` outbox effects only |
| `crates/runtime/forge-agent/src/event_sink.rs` | Async durable-before-publish event boundary |
| `crates/runtime/forge-assistant/src/agent_model.rs` | `AiGateway` ↔ `forge-agent` message bridge |
| `crates/runtime/forge-assistant/src/turn.rs` | Assistant turn orchestration and ownership checks |
| `crates/runtime/forge-assistant/src/audit.rs` | Assistant audit boundary |
| `crates/modules/forge-module-assistant/src/agent_store.rs` | Threads, active runs, event log |
| `crates/modules/forge-module-assistant/src/recovery.rs` | Expired lease, stale invocation and unknown outcome recovery |
| `crates/modules/forge-module-assistant/src/http/operator.rs` | Turn, SSE, approval, cancel routes |
| `apps/forge-admin/server/src/wiring/ai_runs.rs` or assistant wiring | Host construction |
| `apps/forge-admin/web/src/admin/modules/assistant/*` | SSE chat, tool timeline, approval UI |
| `scripts/ai-eval/*`, `scripts/agent-eval/*` | Deterministic behavior/security evals |

---

### Task 1: Make `AiGateway::stream` Semantically Equal to `invoke`

**Files:**
- Modify: `crates/runtime/forge-model/src/gateway.rs`
- Modify: `crates/runtime/forge-model/src/budget.rs`
- Modify: `crates/runtime/forge-model/src/persistence.rs`
- Modify: `crates/adapters/forge-model-providers/src/common.rs`
- Modify: `crates/runtime/forge-assistant/src/agent_model.rs`
- Modify: `crates/runtime/forge-agent/src/driver.rs`
- Create: `apps/forge-admin/server/src/ops/ai_invocation_recovery.rs`
- Test: `crates/runtime/forge-model/tests/streaming.rs`
- Test: `crates/runtime/forge-model/tests/execute.rs`

**Interfaces:**
- Public trait signature stays:

```rust
fn stream<'a>(&'a self, ctx: CallContext, invocation: ModelInvocation) -> AiStreamFuture<'a>;
```

- Internal streaming execution produces one `invocation_id`, one terminal
  `InvocationFinish`, ordered `AttemptRecord`s, usage/cost settlement, and a
  cancellation/unknown finalizer.
- Fallback may switch target or credential only before the first stream event is
  yielded.

- [x] **Step 1: Write failing streaming governance tests**

Using existing gateway fixtures, assert streaming performs:

- RouteKey and snapshot resolution;
- tool-capability eligibility;
- connection, credential and deployment admission;
- tenant budget reservation and commit/release;
- invocation start/finish and attempt ledger writes;
- token and cost settlement;
- same control-plane and route snapshot versions as `invoke`.

- [x] **Step 2: Write failing fallback/cancel tests**

Assert:

- a 429/auth failure before first output falls back only to ordered eligible
  targets, excluding the failed credential;
- a failure after the first emitted text event is reported as terminal and does
  not splice a second provider's output;
- dropping or cancelling an incomplete stream records a terminal
  `cancelled`/`outcome_unknown` state exactly once through explicit async
  finalization or the recovery scanner;
- interruption without final usage records `usage_unknown` and retains a
  reconcilable budget reservation;
- duplicate terminal finalization cannot double-charge or double-write.
- streamed tool-call fragments may omit provider call ids only while incomplete;
  the assembled terminal stream/response fails closed if any completed tool call
  lacks a provider call id; inventing durable call ids is forbidden.

- [x] **Step 3: Run RED**

Run: `cargo test -p forge-model --test streaming --test execute -v`

Expected: FAIL because the current stream path selects one target and bypasses
the shared governance pipeline.

- [x] **Step 4: Refactor around one attempt engine**

Extract shared resolution/admission/credential-selection/cost helpers used by
both `invoke_inner` and streaming. Add explicit `finalize_stream(result).await`
on normal completion/cancellation and a recovery scanner that marks stale
`InFlight` invocations unknown after timeout.

`Drop` may close local resources or enqueue a best-effort wake-up, but it is not
a durable finalizer and cannot own budget/cost settlement. Do not duplicate
admission or invocation code in a second stream-only implementation.

If usage is unavailable mid-stream, retain the reservation as `usage_unknown`
until reconciliation; do not release it as zero-cost.

After gateway parity passes, activate `GatewayAgentModel::stream_complete` and
the driver's streaming path using durable `ModelAttempt` records. Interrupted
attempts restart under a new attempt id.

An adapter may fall back only while zero adapter events (text or tool-call
delta) have been accepted. After the first event, retain the current target and
propagate its terminal result.

- [x] **Step 5: Run GREEN**

Run:

```powershell
cargo test -p forge-model
cargo test -p forge-module-ai-api -p forge-model-providers
```

Expected: PASS.

---

### Task 2: Extend Capability Contract With Description and Schema Documents

**Files:**
- Create: `crates/contracts/forge-contracts/src/capability/schema.rs`
- Modify: `crates/contracts/forge-contracts/src/capability/mod.rs`
- Modify: `crates/contracts/forge-contracts/src/capability/descriptor.rs`
- Modify: `Cargo.toml`
- Test: `crates/contracts/forge-contracts/tests/capability_descriptor.rs`

**Interfaces:**
- Consumes: existing `SchemaRef`, `CapabilityDescriptorBuilder`.
- Produces:

```rust
impl SchemaRef {
    pub fn inline(
        id: impl Into<String>,
        version: &str,
        document: serde_json::Value,
    ) -> CapabilityResult<Self>;
}
```

- Produces builder methods:

```rust
CapabilityDescriptorBuilder::description(impl Into<String>)
CapabilityDescriptorBuilder::input_schema(
    impl Into<String>, &str, serde_json::Value
) -> Self
CapabilityDescriptorBuilder::output_schema(
    impl Into<String>, &str, serde_json::Value
) -> Self
```

- `CapabilityDescriptor` gains `description: String`; `SchemaRef` gains
  `document: Value`. Both are required; there is no serde-default or
  external-reference compatibility path.

- [x] **Step 1: Write the failing schema checksum and validation tests**

Add tests asserting:

- the same object with different key insertion order produces the same checksum;
- `inline` stores the exact schema document;
- an empty description is rejected by the descriptor builder;
- an old descriptor without description/document is rejected;
- a schema whose object `type` is not `"object"` is still parseable at the
  generic contract layer but is rejected by Agent projection in Task 3;
- JSON round trip keeps the description and schema document.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-contracts --test capability_descriptor`

Expected: FAIL because `inline`, `description`, and schema methods do not exist.

- [x] **Step 3: Implement canonical schema hashing**

Add `serde_jcs = "0.4"`, `sha2`, and `hex` as workspace dependencies. Provide
one shared helper at `forge_contracts::canonical::canonical_json_sha256(&Value)`
over RFC 8785 JCS bytes. Do not implement recursive object-key sorting in
individual crates. Do not use a network resolver or external schema registry.

- [x] **Step 4: Implement descriptor fields and builder validation**

Remove the optional document compatibility path and require an inline schema
document. Require non-empty description in both builder and deserialize
validation.

- [x] **Step 5: Run GREEN**

Run: `cargo test -p forge-contracts`

Expected: PASS.

---

### Task 3: Build One Strict Tool Projection for Capability, Docs, and MCP Sources

**Files:**
- Modify: `crates/contracts/forge-contracts/src/agent/model.rs`
- Modify: `crates/runtime/forge-agent/src/capability_tool.rs`
- Modify: `crates/runtime/forge-agent/src/tool.rs`
- Modify: `crates/runtime/forge-agent/Cargo.toml`
- Modify: `crates/runtime/forge-assistant/src/tool_source.rs`
- Modify: `crates/runtime/forge-assistant/src/sources/{capabilities,docs,mcp}.rs`
- Test: `crates/runtime/forge-agent/tests/capability_tools.rs`
- Test: `crates/runtime/forge-assistant/tests/skills.rs`
- Test: `crates/runtime/forge-assistant/tests/docs_source.rs`

**Interfaces:**

```rust
pub struct CapabilityTool {
    pub definition: ToolDefinition,
    pub effect: EffectClass,
    pub approval: ApprovalRequirement,
    pub idempotency: IdempotencyClass,
}
```

- Produces `validate_capability_input(&CapabilityTool, &Value)` and
  `validate_capability_output(...)`.
- `invoke_capability_tool` consumes the full `CapabilityInvokeContext`.
- Produces a catalog-backed tool set:

```rust
pub struct CapabilityToolSet {
    tools: BTreeMap<String, CapabilityTool>,
}

impl CapabilityToolSet {
    pub fn from_catalog(
        catalog: &CapabilityCatalog,
        allowed: &[String],
    ) -> Result<Self, ProjectionError>;

}
```

- Produces one source-neutral projection:

```rust
pub enum TenantScope {
    SingleTenant,
    Tenant(TenantId),
}

pub struct AssistantAuthority {
    pub actor_user_id: String,
    pub tenant: TenantScope,
    pub permission_version: u64,
    pub permissions: Vec<String>,
    pub allowed_tools: Vec<String>,
    pub profile_id: String,
    pub audience: Audience,
}

pub struct AssistantTool {
    pub schema: ToolSchema,
    pub source_key: String,
    pub permission: String,
    pub effect: EffectClass,
    pub idempotency: IdempotencySupport,
}

pub enum IdempotencySupport {
    Unsupported,
    LocalKey,
    RemoteKey,
    NaturalKey,
    Unknown,
}

pub struct ToolExecutionContext {
    pub identity: Identity,
    pub tenant: TenantScope,
    pub actor: ActorKind,
    pub run_id: String,
    pub tool_call_key: ToolCallKey,
    pub idempotency_key: String,
    pub trace_id: String,
    pub deadline_unix_ms: Option<u64>,
    pub cancellation: Cancellation,
    pub profile_id: String,
    pub audience: Audience,
}

pub trait ToolSource: Send + Sync {
    fn source_key(&self) -> &'static str;
    fn project(
        &self,
        profile: &AssistantProfile,
        authority: &AssistantAuthority,
    ) -> Result<Vec<AssistantTool>, ToolSourceError>;

    fn invoke<'a>(
        &'a self,
        ctx: ToolExecutionContext,
        call: ToolCall,
    ) -> Pin<Box<dyn Future<Output = Result<ToolResult, ToolSourceError>> + Send + 'a>>;
}

pub struct AssistantToolCatalog {
    tools: BTreeMap<String, AssistantTool>,
    sources: Vec<Arc<dyn ToolSource>>,
}

impl AssistantToolCatalog {
    pub fn project(
        profile: &AssistantProfile,
        authority: &AssistantAuthority,
        sources: Vec<Arc<dyn ToolSource>>,
    ) -> Result<Self, ToolSourceError>;

    pub fn schemas(&self) -> Vec<ToolSchema>;
    pub fn into_registry(self) -> ToolRegistry;
}
```

- `AssistantToolCatalog` merges profile-enabled sources, rejects duplicate
  qualified names, and builds one `ToolRegistry`.
- `docs.search` input schema is exactly:

```json
{
  "type": "object",
  "properties": {
    "query": {"type": "string", "minLength": 1, "maxLength": 2000},
    "limit": {"type": "integer", "minimum": 1, "maximum": 20}
  },
  "required": ["query"],
  "additionalProperties": false
}
```

- Extend `ToolDefinition`:

```rust
pub struct ToolDefinition {
    pub schema: ToolSchema,
    pub permission: String,
    pub idempotency: IdempotencySupport,
}
```

Delete the permissive `ToolDefinition::new` production constructor. Provide a
`#[cfg(test)]` fixture helper only; production definitions can be created only
from a validated `ToolSchema`/fingerprint.
`CapabilityToolSet` implements `ToolSource`; it does not build a private final
`ToolRegistry`. `AssistantToolCatalog` is the only merge point and builds the
single registry used by the driver.

- [x] **Step 1: Write failing strict-projection tests**

Tests must assert:

- missing description → `PROJECTION_SCHEMA_INVALID`;
- missing schema document → `PROJECTION_SCHEMA_MISSING`;
- top-level non-object or `additionalProperties != false` →
  `PROJECTION_SCHEMA_UNSAFE`;
- a checksum mismatch → `PROJECTION_SCHEMA_DRIFT`;
- Destructive without required idempotency →
  `PROJECTION_IDEMPOTENCY_REQUIRED`;
- mutating/external/destructive without approval path →
  `PROJECTION_APPROVAL_REQUIRED`;
- Event capability remains unsupported.
- a profile that allowlists a Destructive tool without an independent-reviewer
  path fails closed at startup/preflight.
- `ApprovalRequirement` maps to `AgentApprovalPolicy` exactly once
  (None→None, Confirm→ConfirmByActor, IndependentReview→IndependentReview).
- capability, docs, and external MCP sources all return `AssistantTool` with a
  strict local schema and stable source identity;
- `docs.search` uses the trusted profile audience and does not expose an audience
  argument to the model;
- duplicate names across sources fail before model exposure;
- external MCP names stay namespace-qualified.
- every source receives the same trusted ToolExecutionContext.
- nested object schemas reject undeclared properties while explicit typed maps
  remain valid.
- MCP timeout/disconnect/schema-change fixtures classify remote uncertainty
  instead of silently retrying.
- MCP idempotency `Unknown` is not promoted to retryable after a transport error.

- [x] **Step 2: Write failing execution-validation tests**

Use an invoker hit counter. Assert zero hits for:

- missing required property;
- wrong type;
- invalid enum;
- extra property;
- denied permission.

Assert exactly one hit but no accepted result for invalid output schema; the
claim must not be marked succeeded and must never be retried automatically.
Assert one hit and an accepted result for valid input and strict output.

- [x] **Step 3: Run RED**

Run: `cargo test -p forge-agent --test capability_tools -v`

Expected: FAIL on missing fields and validation behavior.

- [x] **Step 4: Implement projection and validation**

Add `jsonschema = { version = "0.65", default-features = false }`. Compile the
schema once in `CapabilityTool` construction or cache it inside the tool set;
do not compile for every request if the catalog is stable. Permission denial is
checked before Python-like schema error detail is returned.

Validate with draft 2020-12 and enforce schema size/depth/pattern/remote-ref
limits. A Capability, docs or MCP source that contains an unsafe/unbounded schema
is not exposed to the model.

Validation order:

```text
known tool → effect/approval/idempotency gates → permission → input schema
→ ledger claim → handler → output schema → result
```

A post-handler output-schema violation marks the run terminally failed, preserves
the claim/result metadata and contract diagnostic, and never retries the call
automatically.

Adapt `CapabilityToolSource`, `DocsToolSource`/`PgDocsToolSource`, and
`McpToolSource` to `AssistantTool`; do not leave any source on the old
`ModelLoop`. Each source converts the common ToolExecutionContext to its own
adapter context; none reconstructs identity/tenant/deadline/cancellation from
model arguments.

- [x] **Step 5: Run GREEN**

Run: `cargo test -p forge-agent`

Expected: PASS.

---

### Task 4: Upgrade Durable Agent Messages to Preserve Tool Calls

**Files:**
- Modify: `crates/contracts/forge-contracts/src/agent/model.rs`
- Modify: `crates/contracts/forge-contracts/src/agent/run_state/mod.rs`
- Modify: `crates/contracts/forge-contracts/src/agent/run_state/store.rs`
- Modify: `crates/runtime/forge-agent/src/model.rs`
- Modify: `crates/contracts/forge-contracts/tests/agent_contract.rs`
- Test: `crates/runtime/forge-agent/tests/run_state.rs`
- Test: `crates/runtime/forge-agent/tests/durable_resume.rs`

**Interfaces:**

```rust
pub const AGENT_RUN_FORMAT: u32 = 2;

pub enum AgentRole {
    System,
    User,
    Assistant,
    Tool,
}

pub enum ToolOrigin {
    Capability {
        id: String,
        version: semver::Version,
    },
    BuiltIn {
        name: String,
    },
    ExternalMcp {
        namespace: String,
    },
}

pub enum AgentApprovalPolicy {
    None,
    ConfirmByActor,
    IndependentReview,
}

pub struct ToolCallKey(String);

pub struct ToolContractFingerprint {
    pub schema_hash: String,
    pub policy_hash: String,
    pub origin: ToolOrigin,
}

pub struct ToolSchema {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
    pub output_schema: Option<serde_json::Value>,
    pub fingerprint: ToolContractFingerprint,
    pub approval: AgentApprovalPolicy,
}

pub struct AgentMessage {
    pub role: AgentRole,
    pub content: String,
    pub name: Option<String>,
    pub tool_call_id: Option<String>,
    pub tool_calls: Vec<PendingToolCall>,
}

pub struct PendingToolCall {
    pub tool_call_key: ToolCallKey,
    pub provider_call_id: String,
    pub name: String,
    pub arguments: serde_json::Value,
    pub schema_hash: String,
    pub approval: AgentApprovalPolicy,
    pub origin: ToolOrigin,
}

pub struct ApprovalEntry {
    pub tool_call_key: ToolCallKey,
    pub decision: ApprovalDecision,
    pub reason: Option<String>,
    pub requested_at_unix: u64,
    pub expires_at_unix: u64,
    pub decided_by_user_id: Option<String>,
}

pub struct AgentRunClaim {
    pub run_id: String,
    pub version: u64,
}

pub struct FencingToken(u64);

pub enum AgentRunStatus {
    Running,
    AwaitingModel,
    AwaitingTools,
    AwaitingApproval,
    OutcomeUnknown,
    Done,
    Failed,
    Cancelled,
}

pub enum ToolExecutionStatus {
    Prepared,
    InFlight,
    Succeeded,
    Failed,
    Unknown,
    Reconciled,
}

pub enum EffectStatus {
    Pending,
    InFlight,
    Succeeded,
    Failed,
    Unknown,
}

pub enum AgentEffect {
    CallModel(ModelRequest),
    ExecuteTool(ToolCall),
}

pub struct PendingEffect {
    pub effect_id: String,
    pub run_id: String,
    pub scope_key: String,
    pub transition_version: u64,
    pub sequence: u64,
    pub effect: AgentEffect,
    pub status: EffectStatus,
    pub attempts: u32,
}

pub struct ModelAttempt {
    pub run_id: String,
    pub turn: u32,
    pub attempt_id: String,
    pub status: ModelAttemptStatus,
    pub started_at_unix: u64,
    pub finished_at_unix: Option<u64>,
}

pub enum ModelAttemptStatus {
    InFlight,
    Completed,
    Interrupted,
    Failed,
}

pub type VersionedStoreFuture<'a, T> =
    Pin<Box<dyn Future<Output = AgentContractResult<T>> + Send + 'a>>;

pub trait AgentRunStore: Send + Sync {
    fn load_versioned<'a>(
        &'a self,
        run_id: &'a str,
    ) -> VersionedStoreFuture<'a, Option<(AgentRunClaim, AgentRunState)>>;

    fn save_versioned<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim>;

    fn save_versioned_with_events<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: Option<u64>,
        events: Vec<AgentStreamEvent>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim>;
    fn save_fenced<'a>(
        &'a self,
        state: &'a AgentRunState,
        expected_version: u64,
        fencing: FencingToken,
        events: Vec<AgentStreamEvent>,
        effects: Vec<PendingEffect>,
    ) -> VersionedStoreFuture<'a, AgentRunClaim>;
}

pub trait ModelAttemptStore: Send + Sync {
    fn begin_attempt<'a>(
        &'a self,
        attempt: ModelAttempt,
    ) -> VersionedStoreFuture<'a, ()>;

    fn finish_attempt<'a>(
        &'a self,
        run_id: &'a str,
        attempt_id: &'a str,
        status: ModelAttemptStatus,
        finished_at_unix: u64,
    ) -> VersionedStoreFuture<'a, ()>;

    fn mark_interrupted<'a>(
        &'a self,
        run_id: &'a str,
    ) -> VersionedStoreFuture<'a, Vec<String>>;
}

impl AgentMessage {
    pub fn assistant_with_calls(
        content: impl Into<String>,
        calls: Vec<PendingToolCall>,
    ) -> Self;
}

impl AgentRunState {
    pub fn with_history(
        run_id: impl Into<String>,
        conversation_id: impl Into<String>,
        input: impl Into<String>,
        history: Vec<AgentMessage>,
        tools: Vec<ToolSchema>,
    ) -> AgentContractResult<Self>;
}
```

- `AgentMessage.tool_calls` stores the assistant response’s calls.
- `ToolSchema.approval` is derived from the Capability projection and
  is copied into every `PendingToolCall`.
- `ToolSchema.fingerprint.origin` carries Capability id/version or source
  identity into the durable call; there is no separate top-level
  `ToolSchema.origin` / `ToolSchema.schema_hash` field.
- `PendingToolCall` copies `origin`, `schema_hash`, and the approval requirement
  from its advertised tool's fingerprint and approval.
- `tool_call_key` is `turn:{turn}:call:{provider_call_id}`. Tool messages use
  `provider_call_id`; ledger, approval, events and result correlation use
  `tool_call_key`.
- `AgentStreamEvent` tool-related variants expose `tool_call_key`, not the
  provider id.
- text/message events expose `attempt_id`; frontend grouping never relies on raw
  sequence alone.
- `arguments_hash` switches from FNV to SHA-256 over RFC 8785 JCS argument
  bytes through the shared canonicalizer.
- `apply_model_response` sets that field before moving calls into
  `pending_tool_calls`.

- [x] **Step 1: Write the failing multi-call history test**

Create a response with calls `c1` and `c2`. Assert:

- the assistant message stores both calls;
- after two results, the next pending `ModelRequest` contains the assistant
  message with both calls and both tool messages;
- IDs do not change.
- a Capability version bump with an unchanged schema checksum is detected on
  resume.
- changing only a tool description changes `schema_hash`.
- changing permission/effect/approval/idempotency changes `policy_hash`.
- stale expected versions fail without overwriting a run.
- a destructive tool cannot be approved by the run owner.
- a mixed batch stops before an approval-required call, preserves earlier
  results, and does not execute later calls until all approvals resolve.

- [x] **Step 2: Write the failing obsolete-format test**

Deserialize a version 1 run fixture without `tool_calls`; assert it is rejected
with an unsupported-format error and is never migrated.

- [x] **Step 3: Run RED**

Run:

```powershell
cargo test -p forge-agent --test run_state --test durable_resume
cargo test -p forge-contracts
```

Expected: FAIL on missing fields/version behavior.

- [x] **Step 4: Implement format v2**

Update all `AgentMessage` and `ToolSchema` literals. Make complete roles,
origins, fingerprints, approval policy and output schema required fields.
Replace invalid-string role handling with `AgentRole`. Reject every format other
than `AGENT_RUN_FORMAT = 2`; do not migrate v1 documents.
Replace the old `AgentRunStore` save/load trait with the new versioned/fenced
trait; do not retain the old methods as aliases.

- [x] **Step 5: Run GREEN**

Run:

```powershell
cargo test -p forge-contracts -p forge-agent
cargo test -p forge-agent-postgres
```

Expected: PASS.

---

### Task 5: Build the `AiGateway` to Agent Model Adapter

**Files:**
- Create: `crates/runtime/forge-assistant/src/agent_model.rs`
- Modify: `crates/runtime/forge-assistant/src/lib.rs`
- Modify: `crates/runtime/forge-assistant/Cargo.toml`
- Modify: `crates/runtime/forge-agent/src/model.rs`
- Modify: `crates/runtime/forge-agent/src/lib.rs`
- Test: `crates/runtime/forge-assistant/tests/agent_model.rs`

**Interfaces:**

```rust
#[derive(Debug, Clone)]
pub enum ModelTurnEvent {
    TextDelta { text: String },
    Completed(ModelResponse),
}

pub type ModelTurnStream<'a> =
    Pin<Box<dyn Stream<Item = AgentContractResult<ModelTurnEvent>> + Send + 'a>>;

pub trait StreamingModelGateway: ModelGateway {
    fn stream_complete<'a>(&'a self, request: &'a ModelRequest) -> ModelTurnStream<'a>;
}

pub struct GatewayAgentModel {
    gateway: Arc<dyn AiGateway>,
    route: RouteKey,
}

impl GatewayAgentModel {
    pub fn new(gateway: Arc<dyn AiGateway>, route: RouteKey) -> Self;
}
```

- Implements both `forge_agent::ModelGateway` (`invoke`) and
  `forge_agent::StreamingModelGateway` (`AiGateway::stream`).
- Produces `ChatRequest` items from `AgentMessage` history.
- Maps `ToolSpec.parameters` from `ToolSchema.parameters`.
- Maps completed `ChatItem::ToolCall` into `PendingToolCall`.
- Copies `ToolSchema.approval` into the call.
- Emits provider text deltas as `ModelTurnEvent::TextDelta`; emits
  `ModelTurnEvent::Completed` only after the full tool-call set is assembled.

- [x] **Step 1: Write failing protocol-mapping tests**

Use a recording fake `AiGateway`. Assert:

- system/user/assistant/tool roles are distinct;
- assistant tool calls become `ChatItem::ToolCall`;
- tool results become `ChatItem::ToolResult` with the same call id;
- two calls preserve order and IDs;
- tool parameters are the exact strict schema, not
  `additionalProperties: true`;
- the approval flag survives mapping;
- the complete `ToolOrigin` including Capability version survives mapping;
- schema and policy fingerprints both survive mapping.
- `CallContext` carries actor, tenant, run id, deadline, and trace id.

- [x] **Step 2: Write failing malformed-response tests**

Missing call id, unknown tool name, duplicate call id, or malformed arguments
must return an `AgentContractError`; no tool call reaches the driver.

- [x] **Step 3: Run RED**

Run: `cargo test -p forge-assistant --test agent_model -v`

Expected: FAIL because adapter does not exist.

- [x] **Step 4: Implement the adapter**

Use `AiGateway::invoke` first. The adapter's `stream_complete` implementation is
activated only after Task 1 proves gateway streaming governance. Do not call
provider SDKs. Do not build a single flattened `# recent_turns` string.

- [x] **Step 5: Run GREEN**

Run: `cargo test -p forge-assistant --test agent_model`

Expected: PASS.

---

### Task 6: Implement the Async Multi-Turn Agent Driver

**Files:**
- Create: `crates/runtime/forge-agent/src/driver.rs`
- Create: `crates/runtime/forge-agent/src/event_sink.rs`
- Create: `crates/runtime/forge-agent/src/transition.rs`
- Create: `crates/runtime/forge-agent/src/effect.rs`
- Modify: `crates/contracts/forge-contracts/src/agent/run_state/mod.rs`
- Modify: `crates/runtime/forge-agent/src/lib.rs`
- Modify: `crates/runtime/forge-agent/src/approval.rs`
- Test: `crates/runtime/forge-agent/tests/driver.rs`

**Interfaces:**

```rust
pub enum AgentTransition {
    ModelCompleted(ModelResponse),
    ModelInterrupted { attempt_id: String, reason: String },
    Approve { tool_call_key: ToolCallKey, reviewer_id: String },
    Reject {
        tool_call_key: ToolCallKey,
        reviewer_id: String,
        reason: String,
    },
    ToolSucceeded { tool_call_key: ToolCallKey, output: serde_json::Value },
    ToolFailed { tool_call_key: ToolCallKey, code: String, message: String },
    ToolUnknown { tool_call_key: ToolCallKey, code: String },
    Reconcile { tool_call_key: ToolCallKey, result: serde_json::Value },
    Recover { attempt_id: String },
    Cancel { reason: String },
}

pub struct TransitionResult {
    pub next_state: AgentRunState,
    pub effects: Vec<AgentEffect>,
    pub events: Vec<AgentEvent>,
}

pub fn reduce(
    state: &AgentRunState,
    transition: AgentTransition,
) -> Result<TransitionResult, AgentTransitionError>;

pub enum DriverOutcome {
    WaitingForApproval { tool_call_keys: Vec<ToolCallKey> },
    WaitingForInput,
    Finished,
    OutcomeUnknown { code: String },
    Failed { code: String, message: String },
    Cancelled,
}

pub struct DriverLimits {
    pub max_model_turns: u32,
    pub max_tool_calls: u32,
    pub run_timeout: Option<Duration>,
    pub tool_timeout: Duration,
    pub approval_ttl: Duration,
    pub max_tool_result_bytes: usize,
}

pub enum ApprovalAction {
    Execute,
    NeedApproval,
    Denied { reason: String },
    AlreadyDecided { approved: bool },
}

pub enum DrainOutcome {
    Executed { tool_call_key: ToolCallKey },
    PausedForApproval { tool_call_keys: Vec<ToolCallKey> },
    BatchComplete,
    StoppedUnknown { tool_call_key: ToolCallKey, code: String },
}

pub struct ApprovalExecutor {
    // no I/O; classifies durable pending calls + ApprovalEntry
}

impl ApprovalExecutor {
    pub fn classify(
        &self,
        call: &PendingToolCall,
        entry: Option<&ApprovalEntry>,
    ) -> ApprovalAction;

    /// Walk pending calls in provider order until the first undecided
    /// approval-required call. Never invokes handlers itself; returns which
    /// call the driver may put on the outbox as `ExecuteTool`.
    pub fn next_executable(
        &self,
        state: &AgentRunState,
    ) -> AgentContractResult<DrainOutcome>;
}

pub struct AgentDriver {
    pub model: Arc<dyn ModelGateway>,
    pub approvals: ApprovalExecutor,
    pub attempts: Arc<dyn ModelAttemptStore>,
    pub limits: DriverLimits,
}

pub trait AgentEventSink: Send + Sync {
    fn emit<'a>(
        &'a self,
        event: AgentStreamEvent,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>>;
}

pub trait RunControl: Send + Sync {
    fn wait_cancelled<'a>(
        &'a self,
        run_id: &'a str,
    ) -> Pin<Box<dyn Future<Output = AgentContractResult<()>> + Send + 'a>>;
}

impl AgentDriver {
    pub async fn drive<S: AgentRunStore>(
        &self,
        store: &S,
        run_id: &str,
        fencing: FencingToken,
        cancel: &Cancellation,
        control: &dyn RunControl,
        events: &dyn AgentEventSink,
    ) -> AgentContractResult<DriverOutcome>;
}
```

- Every state transition is saved before the next model/tool action.
- Transitions are applied by the pure reducer; the driver dispatches only
  reducer-returned effects.
- Illegal transitions fail without mutating state.
- The reducer is the only state-transition authority; driver branches may not
  write `AgentRunState` directly.
- Effect ownership: `drive()` (lease owner) commits `TransitionResult` then
  **itself** claims/finishes outbox rows via `claim_next_effect` /
  `finish_effect`. There is no second competing effect worker.
- Outbox contains only `CallModel` / `ExecuteTool`. Events, waits, and
  completion are state projections, never outbox jobs.
- Idempotency keys for assistant tools are exactly
  `assistant:{run_id}:{tool_call_key}`.
- Every save uses `save_versioned` with the version loaded for this transition;
  a conflict aborts without applying the next model/tool action.
- Driver state transitions use `save_fenced`; approval-only transitions use
  versioned CAS when the run is `AwaitingApproval` and no tool executes.
- State-changing events and the run version commit atomically through
  `save_versioned_with_events`; standalone text deltas use the event sink.
- Every emitted event is durably appended by the sink before live publication.
- Reducer `AgentEvent` maps to durable `AssistantRunEvent` in the assistant
  module (`project_agent_event`); `AgentStreamEvent` is the driver-facing
  ephemeral alias only.
- The first implementation consumes `ModelGateway::complete`. Task 1 later adds
  `stream_complete` behind the same state transitions; no tool executes until a
  complete model response is applied. Missing provider call ids on a completed
  response fail closed.
- Each model call begins an attempt before provider I/O and finishes it with
  completed/failed/interrupted. Recovery opens a new attempt id when retrying.
- `AwaitingTools` uses `ApprovalExecutor::next_executable` then enqueues
  `ExecuteTool` effects; it does not bypass the outbox.
- `AwaitingApproval` loads approval actions from durable pending calls.
- Tool and model futures are raced with both local cancellation and durable
  `RunControl::wait_cancelled`.
- `ToolExecutionContext` is constructed once per call and passed to every source;
  sources cannot reconstruct trusted fields.
- Result size is capped after redaction; ledger keeps the allowed structured
  result. Defaults: `max_tool_result_bytes = 64 KiB` (model-exposed), stored
  tool result cap 256 KiB, per design §13.3.

- [x] **Step 1: Write failing multi-round tests**

Scripted model:

```text
round 1 → calls read.orders and read.customers
round 2 → calls read.order_items using a value from round 1
round 3 → final message
```

Assert three capability hits, three matching tool-result messages, and one final
answer.

Also assert:

- invalid transitions for every state fail with no byte-level state mutation;
- a scripted transition stream produces the expected effect sequence;
- the driver cannot dispatch an effect not returned by the reducer;
- state/events/outbox are committed as one transition result before dispatch;
- the transition/effect types remain serializable and contain no provider SDK
  handle.

- [x] **Step 2: Write failing pause/resume/limit tests**

Assert:

- write pauses before handler;
- approval executes once;
- rejection produces a tool-result denial and the model continues;
- an expired approval cannot transition to execution;
- max model turns and tool calls stop with an explicit error;
- cancellation stops an in-flight step;
- cancellation after an uncooperative handler starts records an unknown
  outcome rather than a safe cancellation;
- restarting an interrupted model turn emits a new attempt id and never merges
  old partial text;
- schema/permission/business validation errors return structured results to the
  model without side effects;
- transient retry occurs only for explicitly idempotent tools; timeout/unknown
  stops the batch and never auto-retries;
- output over the byte limit is truncated with a stable marker.

- [x] **Step 3: Run RED**

Run: `cargo test -p forge-agent --test driver -v`

Expected: FAIL because the driver does not exist.

- [x] **Step 4: Implement the driver and ToolContext changes**

Add `tool_call_key` and `idempotency_key` to `ToolContext`. Pass the key to
Capability invocation. Do not auto-retry non-idempotent calls.

Implement `transition.rs` first as a pure state reducer and `effect.rs` as the
explicit executor contract. Only then wire `driver.rs` to persist a checkpoint
before dispatching each effect.

- [x] **Step 5: Run GREEN**

Run: `cargo test -p forge-agent`

Expected: PASS.

---

### Task 7: Carry Trusted Tenant, Profile Authority, and Reauthorize Resume

**Files:**
- Modify: `crates/contracts/forge-contracts/src/capability/binding.rs`
- Modify: `crates/runtime/forge-agent/src/capability_tool.rs`
- Create: `crates/runtime/forge-assistant/src/authority.rs`
- Modify: `crates/runtime/forge-assistant/src/tool_source.rs`
- Modify: `crates/runtime/forge-assistant/src/sources/capabilities.rs`
- Modify: `apps/forge-admin/server/src/http/runs.rs`
- Test: `crates/runtime/forge-assistant/tests/authority.rs`
- Test: `apps/forge-admin/server/tests/run_review.rs`

**Interfaces:**

```rust
pub fn read_tenant_scope_from_identity(identity: &Identity) -> Result<TenantScope, String>;

#[derive(Serialize, Deserialize)]
pub struct AssistantRunMetadata {
    pub actor_user_id: String,
    pub tenant: TenantScope,
    pub scope_key: String,
    pub permission_version: u64,
    pub profile_id: String,
    pub audience: Audience,
    pub conversation_id: String,
}
```

- `CapabilityInvokeContext` gains required `tenant: TenantScope` and optional
  `run_id` / `tool_call_key` (`Option`). Interactive assistant tools always set
  both; durable `/admin/runs` sets `run_id` and leaves `tool_call_key` unset
  when not tool-scoped.
- `ModuleContextBridge` uses `ctx.tenant`.
- Assistant and durable-run paths both call the same `invoke_capability_tool`
  helper so authz, schema, idempotency, approval gate, and audit ordering cannot
  diverge (anti-goal #8). Add a shared-path test that asserts identical denial
  ordering for a forged unauthorized invoke from both surfaces.
- `AssistantRunMetadata` is stored under one versioned metadata key; do not
  scatter security-critical facts across ad hoc string keys.

- [x] **Step 1: Write failing tenant-propagation tests**

Assert the Capability invoker receives the trusted `TenantId`, and a model
attempt to include `tenant_id` in tool arguments cannot override it.

- [x] **Step 2: Write failing resume-authority tests**

Assert resume fails closed when:

- current user id differs from the run owner;
- tenant differs;
- permission version changed;
- the tool is no longer in the profile allowlist;
- the user no longer holds the Capability permission;
- the stored `ToolOrigin::Capability.version` differs from the current catalog
  version;
- an operator run is presented to a customer profile, or vice versa.
- starting a durable `/admin/runs` request carries the authenticated tenant
  instead of `tenant: None`.

- [x] **Step 3: Run RED**

Run: `cargo test -p forge-assistant --test authority -v`

Expected: FAIL.

- [x] **Step 4: Implement trusted authority construction**

The host builds `AssistantAuthority` from `CurrentUser`. Never deserialize it
from the chat request body. On approval/cancel/reconnect, reload the actor from
authentication and compare with run metadata.

- [x] **Step 5: Run GREEN**

Run:

```powershell
cargo test -p forge-agent -p forge-assistant
```

Expected: PASS.

---

### Task 8: Persist Scoped Threads, Runs, Events, and Run Control

**Files:**
- Create: `crates/modules/forge-module-assistant/src/agent_store.rs`
- Create: `crates/modules/forge-module-assistant/src/recovery.rs`
- Modify: `crates/modules/forge-module-assistant/src/migrations.rs`
- Modify: `crates/modules/forge-module-assistant/src/runtime.rs`
- Modify: `crates/modules/forge-module-assistant/Cargo.toml`
- Modify: `crates/adapters/forge-agent-postgres/src/{schema,store}.rs`
- Test: `crates/modules/forge-module-assistant/tests/agent_store.rs`
- Test: `crates/modules/forge-module-assistant/tests/migrations.rs`

**Interfaces:**

```rust
pub struct AssistantThread {
    pub conversation_id: String,
    pub actor_user_id: String,
    pub tenant: TenantScope,
    pub scope_key: String,
    pub audience: Audience,
    pub summary: String,
    pub active_run_id: Option<String>,
    pub version: u64,
}

pub struct AssistantMessage {
    pub conversation_id: String,
    pub scope_key: String,
    pub actor_user_id: String,
    pub message_seq: u64,
    pub role: AgentRole,
    pub payload: serde_json::Value,
    pub run_id: Option<String>,
    pub at_unix: u64,
}

pub struct AssistantRunEvent {
    pub run_id: String,
    pub tenant: TenantScope,
    pub scope_key: String,
    pub actor_user_id: String,
    pub conversation_id: String,
    pub seq: u64,
    pub kind: AssistantRunEventKind,
    pub at_unix: u64,
}

pub struct RunLease {
    pub run_id: String,
    pub owner_id: String,
    pub fencing_token: u64,
    pub acquired_at_unix: u64,
    pub heartbeat_at_unix: u64,
    pub expires_at_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", content = "payload", rename_all = "snake_case")]
pub enum AssistantRunEventKind {
    RunStarted,
    MessageStarted { attempt_id: String },
    TextDelta { attempt_id: String, text: String },
    MessageInterrupted { attempt_id: String },
    MessageRestarted { attempt_id: String },
    MessageCompleted { attempt_id: String },
    ToolCallStarted {
        tool_call_key: String,
        tool: ToolOrigin,
    },
    ToolResult {
        tool_call_key: String,
        output: serde_json::Value,
    },
    ApprovalRequired {
        tool_call_key: String,
        origin: ToolOrigin,
        effect: EffectClass,
        summary: String,
        arguments_preview: serde_json::Value,
        expires_at_unix: u64,
    },
    ApprovalDecided {
        tool_call_key: String,
        approved: bool,
        decided_by_user_id: String,
    },
    RunFinished,
    RunCancelled,
    RunFailed { code: String, message: String },
}

#[derive(Debug, thiserror::Error)]
pub enum AssistantStoreError {
    #[error("not found")]
    NotFound,
    #[error("forbidden")]
    Forbidden,
    #[error("version conflict: expected {expected}, found {actual}")]
    VersionConflict { expected: u64, actual: u64 },
    #[error("storage: {0}")]
    Storage(String),
}

pub type AssistantStoreFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, AssistantStoreError>> + Send + 'a>>;

pub trait AssistantAgentStore: Send + Sync {
    fn load_thread<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        audience: Audience,
        conversation_id: &'a str,
    ) -> AssistantStoreFuture<'a, Option<AssistantThread>>;

    fn load_messages<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        conversation_id: &'a str,
        after_seq: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantMessage>>;

    fn append_message<'a>(
        &'a self,
        message: AssistantMessage,
        expected_seq: u64,
    ) -> AssistantStoreFuture<'a, AssistantMessage>;

    fn claim_active_run<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        run_id: &'a str,
        expected_version: u64,
    ) -> AssistantStoreFuture<'a, ()>;

    fn save_event<'a>(
        &'a self,
        event: AssistantRunEvent,
        expected_seq: u64,
    ) -> AssistantStoreFuture<'a, AssistantRunEvent>;

    fn events_after<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
        after_seq: u64,
        limit: usize,
    ) -> AssistantStoreFuture<'a, Vec<AssistantRunEvent>>;

    fn finish_turn<'a>(
        &'a self,
        thread: &'a mut AssistantThread,
        state: &'a AgentRunState,
    ) -> AssistantStoreFuture<'a, ()>;

    fn request_cancel<'a>(
        &'a self,
        actor_user_id: &'a str,
        scope_key: &'a str,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, ()>;

    fn wait_cancel_requested<'a>(
        &'a self,
        run_id: &'a str,
    ) -> AssistantStoreFuture<'a, ()>;

    fn acquire_lease<'a>(
        &'a self,
        scope_key: &'a str,
        run_id: &'a str,
        owner_id: &'a str,
        ttl_secs: u64,
    ) -> AssistantStoreFuture<'a, RunLease>;

    fn renew_lease<'a>(
        &'a self,
        lease: &'a RunLease,
        ttl_secs: u64,
    ) -> AssistantStoreFuture<'a, RunLease>;

    fn release_lease<'a>(
        &'a self,
        lease: &'a RunLease,
    ) -> AssistantStoreFuture<'a, ()>;

    fn validate_fencing<'a>(
        &'a self,
        lease: &'a RunLease,
    ) -> AssistantStoreFuture<'a, ()>;

    fn claim_next_effect<'a>(
        &'a self,
        lease: &'a RunLease,
    ) -> AssistantStoreFuture<'a, Option<PendingEffect>>;

    fn finish_effect<'a>(
        &'a self,
        lease: &'a RunLease,
        effect_id: &'a str,
        status: EffectStatus,
    ) -> AssistantStoreFuture<'a, ()>;
}
```

- Implement `PgAssistantAgentStore` over `PgAgentRunStore` and SQLx/Postgres.
- Implement the single new `AgentRunStore` trait for the adapter; do not keep
  the old save/load trait alongside it.
- Every row update checks the current lease token in the same SQL statement.
- Migration inventory (all required; match design §13.1–§13.2):
  - alter `forge_agent_runs` with `tenant_id`, `scope_key`, `actor_user_id`;
  - create `assistant_thread`;
  - create `assistant_message` (canonical history; owns `message_seq`);
  - create `assistant_run_event`;
  - create `assistant_effect_outbox`;
  - create `assistant_run_control`;
  - create `assistant_run_lease`;
  - create `assistant_model_attempt`.
- Reuse `forge_agent_runs` base schema from `forge-agent-postgres::SCHEMA_SQL`;
  do not copy the table definition.
- Recovery scans expired leases and stale `InFlight` model/tool claims, marking
  uncertain outcomes rather than replaying them. A lost `NOTIFY` is recovered by
  the same scanner for approved-pending / outbox-pending runs.

- [x] **Step 1: Write failing store tests**

Assert:

- thread messages survive process reload;
- only one active run can own a conversation;
- event sequence is contiguous and idempotent;
- two concurrent approvals at the same expected version have exactly one winner;
- a forced event-insert failure rolls back the run-state version change, and a
  forced run update failure writes no state-changing event;
- a crash after commit but before effect dispatch leaves a recoverable pending
  `CallModel`/`ExecuteTool` effect;
- duplicate effect delivery is rejected by `effect_id` and the existing
  model-attempt/tool-ledger/idempotency checks;
- two instances attempt lease acquisition: exactly one wins;
- an expired lease can be replaced only with a greater fencing token;
- a stale owner cannot write state or execute a tool;
- `events_after(seq)` returns only later events;
- cross-user/cross-tenant thread load is denied before data is returned;
- finishing a turn clears the active run and appends messages once.
- retention removes message/tool/event content while preserving required
  terminal audit references.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-module-assistant --test agent_store --test migrations`

Expected: FAIL.

- [x] **Step 3: Implement schema and store**

Use transaction boundaries for:

```text
claim active run + save initial run
append canonical messages
save event with next seq
write pending effect outbox rows for state transition
finish run + append thread messages + clear active run
request durable cancel
acquire/renew/release lease with monotonic fencing
```

`assistant_run_event` is append-only. A duplicate `(run_id, seq)` is a conflict,
not an overwrite.
`assistant_message` is the sole canonical conversation history; the thread row
stores summary/metadata only. `assistant_effect_outbox` contains only
`CallModel`/`ExecuteTool` effects and is keyed by transition version + sequence.
All assistant run, event, and control queries include tenant and actor scope in
SQL. Add `tenant_id`/`scope_key`/`actor_user_id` to the reused Agent run table
through a versioned migration; do not rely on random run ids as isolation.
Use a non-null `scope_key` (`tenant:<id>` or `single-tenant`); never use an empty
tenant string as a wildcard.

- [x] **Step 4: Run GREEN**

Run:

```powershell
cargo test -p forge-module-assistant --test agent_store --test migrations
```

Expected: PASS. PG-backed tests follow the repository's `REQUIRE_PG` pattern and
soft-skip only when the documented environment is absent.

---

### Task 9: Build the Turn Service and Remove the Legacy Execution Stack

> **Cutover merge unit:** Tasks 9 + 10 + 11 must ship together. Do not merge
> engine deletion without the new HTTP/SSE routes and Admin UI.

**Files:**
- Create: `crates/runtime/forge-assistant/src/turn.rs`
- Create: `crates/runtime/forge-assistant/src/audit.rs`
- Delete: `crates/runtime/forge-assistant/src/{engine.rs,model_loop.rs,confirmation.rs,store.rs}`
- Delete: `crates/runtime/forge-agent/src/{runner.rs,checkpoint.rs}`
- Delete: `crates/contracts/forge-contracts/src/agent/run_state/step.rs`
- Delete: `crates/modules/forge-module-assistant/src/store.rs`
- Delete: `crates/adapters/forge-agent-rig/`
- Delete: `crates/runtime/forge-assistant/tests/{engine.rs,eval.rs,model_gateway.rs,gateway_route.rs}`
- Delete: `crates/runtime/forge-agent/tests/agent_runtime.rs`
- Modify: `Cargo.toml`
- Modify: `crates/testing/forge-conformance/Cargo.toml`
- Modify: `crates/testing/forge-conformance/src/agent.rs`
- Modify: `crates/testing/forge-testkit/src/lib.rs`
- Modify: `examples/agent-cli/src/main.rs`
- Modify: `crates/modules/forge-module-assistant/src/migrations.rs`
- Modify: `crates/runtime/forge-assistant/src/lib.rs`
- Modify: `crates/runtime/forge-assistant/Cargo.toml`
- Test: `crates/runtime/forge-assistant/tests/turn.rs`
- Test: `crates/modules/forge-module-assistant/tests/operator.rs`

**Interfaces:**

```rust
pub struct AssistantPageContext {
    pub route: String,
    pub resource_id: Option<String>,
    pub record_id: Option<String>,
    pub filters: BTreeMap<String, String>,
    pub selection: Option<String>,
}

// Limits: route 512 bytes, resource id 128, record id 256, at most 20 filters,
// filter key 64, filter value 256, selection 4,000. Unknown JSON fields fail.
pub struct AssistantAuditRow {
    pub run_id: String,
    pub conversation_id: String,
    pub actor_user_id: String,
    pub tenant: TenantScope,
    pub profile_id: String,
    pub tool: ToolOrigin,
    pub tool_call_key: ToolCallKey,
    pub decision: AssistantAuditDecision,
    pub arguments_hash: String,
    pub result_hash: Option<String>,
    pub error_code: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantAuditDecision {
    Allowed,
    PendingApproval,
    Approved,
    Denied,
    Failed,
}

pub trait AssistantAuditSink: Send + Sync {
    fn tool_attempt<'a>(
        &'a self,
        row: AssistantAuditRow,
    ) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send + 'a>>;
}

pub struct AssistantTurnService {
    pub model: Arc<dyn StreamingModelGateway>,
    pub tools: AssistantToolCatalog,
    pub store: Arc<dyn AssistantAgentStore>,
    pub audit: Arc<dyn AssistantAuditSink>,
    pub limits: DriverLimits,
}
```

- Produces:

```rust
pub struct TurnAccept {
    pub conversation_id: String,
    pub run_id: RunId,
    pub status: AgentRunStatus,
}

pub async fn start_turn(
    &self,
    authority: AssistantAuthority,
    conversation_id: String,
    message: String,
    context: Option<AssistantPageContext>,
) -> Result<TurnAccept, AssistantTurnError>;

/// CAS decision + event, then NOTIFY `assistant_run_wake`. Never executes tools.
pub async fn submit_approval(
    &self,
    authority: AssistantAuthority,
    run_id: &str,
    tool_call_key: ToolCallKey,
    decision: ApprovalDecision,
    reason: Option<String>,
) -> Result<(), AssistantTurnError>;

/// Lease owner only. Continues drive() / outbox claim loop after wake or recovery.
pub async fn resume_run(
    &self,
    run_id: &str,
    owner_id: &str,
) -> Result<DriverOutcome, AssistantTurnError>;

pub async fn cancel(
    &self,
    authority: AssistantAuthority,
    run_id: &str,
) -> Result<(), AssistantTurnError>;

pub async fn reconcile_unknown(
    &self,
    authority: AssistantAuthority,
    run_id: &str,
    tool_call_key: ToolCallKey,
    result: serde_json::Value,
) -> Result<(), AssistantTurnError>;

pub async fn abandon_unknown(
    &self,
    authority: AssistantAuthority,
    run_id: &str,
) -> Result<(), AssistantTurnError>;
```

- `submit_approval` only CAS-writes the decision/event and `NOTIFY`s
  `assistant_run_wake` for that `run_id`. Lost NOTIFY is recovered by the
  Task 8 scanner.
- [x] Host wiring listens on `assistant_run_wake` (and recovery poll) and calls
  `resume_run` only after acquiring the lease.
- Builds the run from persisted history, drives it, persists events, and finishes
  the thread.
- Acquires a lease before driving and renews it while executing; fencing is
  rechecked before every tool side effect.
- Passes the active `FencingToken` into every driver transition and model/tool
  execution boundary.
- Commits `TransitionResult` state, events and effect outbox atomically before
  the same `drive()` loop claims effects.
- Implements `AgentEventSink` by projecting `AgentEvent` → `AssistantRunEvent`
  and persisting before local broadcast.
- Implements `RunControl` through durable cancel polling.
- Runs an explicit async finalization path and leaves crash cleanup to the
  recovery scanner.
- Until Task 1 lands, construct with `ModelGateway::complete` behind the
  `StreamingModelGateway` trait (stream path returns unimplemented or falls back
  to complete); product cutover does not wait on streaming governance.

- [x] **Step 1: Write failing end-to-end service tests**

Assert:

- read-only multi-call completes and appends one assistant answer;
- mutating call pauses, leaves active run id, and clears handler hits on reject;
- approval submit alone performs no tool execution;
- an approval-triggered worker resumes under a lease and executes exactly once;
- cancel is terminal and no later event can append;
- audit contains starting user, run, tool origin, decision, duration,
  result hash, and no raw secrets;
- operator and customer profiles use the same service and cannot cross-read or
  cross-invoke;
- page context is present in model messages as quoted data and grants no access.
- losing the lease cancels local work and prevents further writes/tool calls.
- a failed required pre-call audit prevents execution; a post-call
  instrumentation failure produces `OutcomeUnknown`, not success.
- source search finds no symbol/import/route/table from the deleted legacy stack.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-assistant --test turn -v`

Expected: FAIL.

- [x] **Step 3: Implement turn orchestration and audit adapter**

Use the host's `forge_admin_runtime::AuditSink` only through an adapter in the
assistant Module. `forge-assistant` keeps its own narrow trait and does not
depend on Admin runtime.

Perform the clean deletion in the same change:

- remove old assistant engine/model loop/confirmation/conversation store;
- remove `AgentRunner`, `Planner`, `AgentStep`, `MemoryCheckpointer`;
- remove `forge-agent-rig` and its workspace/conformance dependencies;
- point `agent-cli` and conformance at the new driver;
- drop `assistant_conversation` in the development migration and remove its
  old store;
- remove all tests that asserted the old one-tool loop.

The cutover migration includes:

```sql
DROP TABLE IF EXISTS assistant_conversation;
```

No copy, backfill or dual-read path is permitted.

- [x] **Step 4: Run GREEN**

Run:

```powershell
cargo test -p forge-assistant --test turn
cargo test -p forge-module-assistant --test operator
```

Expected: PASS.

---

### Task 10: Replace Operator and Customer HTTP Surfaces With Run + SSE

> **Cutover merge unit:** land with Task 9 and Task 11.

**Files:**
- Modify: `crates/modules/forge-module-assistant/src/http/operator.rs`
- Modify: `crates/modules/forge-module-assistant/src/http/customer.rs`
- Modify: `crates/modules/forge-module-assistant/src/http/mod.rs`
- Modify: `crates/modules/forge-module-assistant/src/menus.rs`
- Modify: `crates/modules/forge-module-assistant/src/runtime.rs`
- Modify: `apps/forge-admin/server/src/wiring/ai_runtime.rs`
- Modify: `apps/forge-admin/server/src/openapi/ops/ai.rs`
- Test: `crates/modules/forge-module-assistant/tests/operator_http.rs`
- Test: `apps/forge-admin/server/tests/profile_assistant.rs`

**Interfaces:**

Routes:

```text
POST /admin/assistant/conversations/{conversation_id}/turns
GET  /admin/assistant/conversations/{conversation_id}
GET  /admin/assistant/runs/{run_id}/events?after={seq}
POST /admin/assistant/runs/{run_id}/approval
POST /admin/assistant/runs/{run_id}/cancel
POST /admin/assistant/runs/{run_id}/reconcile   (operator only)
POST /admin/assistant/runs/{run_id}/abandon     (operator only)
```

- Customer equivalents for turn/history/events/approval/cancel live under
  `/assistant/conversations/...`, `/assistant/runs/...`, and use the customer
  session middleware. Reconcile/abandon are operator-only.
- POST turn body: `{ "message": "...", "context": AssistantPageContext? }`.
- POST turn response: `{ "conversation_id", "run_id", "status" }`.
- GET conversation response: `{ "conversation_id", "summary", "active_run_id",
  "active_run_status", "messages": [...] }`.
- Approval body: `{ "tool_call_key": "...", "decision": "approve|reject",
  "reason": "..." }`.
- Conflict bodies: HTTP `409` with `{ "code": "run_waiting_approval" }` or
  `{ "code": "run_active" }`.
- SSE uses `text/event-stream`, `id: <seq>`, `event: <kind>`, and JSON `data`.
- `approval_required` data must include `tool_call_key`, `origin`, `effect`,
  `summary`, `arguments_preview`, `expires_at_unix`.

- [x] **Step 1: Write failing HTTP tests**

Assert:

- unauthenticated request is rejected;
- conversation ids are scoped to the authenticated user;
- starting a turn returns `{ conversation_id, run_id, status }`;
- GET conversation returns history + active run fields;
- event replay works with `after` and `Last-Event-ID`;
- conflicting `after` and `Last-Event-ID` returns `400`;
- approval does not accept arguments from the client;
- approval handler never invokes a tool; it only commits the decision/event and
  `NOTIFY`s `assistant_run_wake`;
- destructive approval by the run owner is rejected even if that user has
  `assistant.approval.review`;
- cross-user/cross-tenant run access returns no run data;
- active conversation returns `409` `{ "code": "run_active" }`; approval-waiting
  returns `409` `{ "code": "run_waiting_approval" }`;
- a cancel posted to an instance that does not own the run becomes visible to
  the owner through durable run control;
- reconcile/abandon resolve or clear `OutcomeUnknown` on the operator surface only;
- operator/customer routes use different authentication and profile authority;
- page context is bounded and never grants access;
- old `/admin/assistant/chat` is absent.

- [x] **Step 2: Run RED**

Run:

```powershell
cargo test -p forge-module-assistant --test operator_http -v
cargo test -p forge-admin-server --features module-assistant --test profile_assistant -v
```

Expected: FAIL.

- [x] **Step 3: Implement routes and stream bridge**

Use Axum native routing and `tokio_stream`/`async_stream`-equivalent without
adding a second HTTP framework. The event table is authoritative:

1. open PostgreSQL notification subscription;
2. read max `seq` as high watermark;
3. fetch `(after_seq, high_watermark]`;
4. drain notifications that arrived during the fetch;
5. fetch again from the last emitted sequence;
6. continue on notification/poll and detect sequence gaps.

Broadcast only wakes the reader. It is not a second event store. If both
`Last-Event-ID` and `after` are present and differ, return `400`.

- [x] **Step 4: Wire the host service**

Build `AssistantTurnService`, `PgAssistantAgentStore`, `GatewayAgentModel`,
`AssistantToolCatalog`, and persistent audit before publishing operator and
customer runtime slots. Contribute `assistant.chat` and
`assistant.approval.review` explicitly.

- [x] **Step 5: Run GREEN**

Run:

```powershell
cargo test -p forge-module-assistant
cargo test -p forge-admin-server --features module-assistant --test profile_assistant
```

Expected: PASS.

---

### Task 11: Replace the Assistant UI With Context-Aware Reconnectable SSE Chat

> **Cutover merge unit:** land with Task 9 and Task 10. Customer HTTP is covered
> by Task 10; the product Admin UI lives only under `apps/forge-admin/web`.

**Files:**
- Modify: `apps/forge-admin/web/src/admin/shell/admin-api.ts`
- Create: `apps/forge-admin/web/src/admin/modules/assistant/api.ts`
- Create: `apps/forge-admin/web/src/admin/modules/assistant/eventStream.ts`
- Create: `apps/forge-admin/web/src/admin/modules/assistant/types.ts`
- Modify: `apps/forge-admin/web/src/admin/modules/assistant/AssistantPage.tsx`
- Modify: `apps/forge-admin/web/src/admin/query/keys.ts`
- Modify: `apps/forge-admin/web/src/admin/shell/i18n/{zh-CN,en-US}.ts`
- Test: `apps/forge-admin/web/tests/pages/assistant-runtime.test.tsx`
- Test: `apps/forge-admin/web/tests/admin/assistant-event-stream.test.ts`

**Interfaces:**

```ts
type AssistantEvent = {
  run_id: string;
  seq: number;
  attempt_id?: string;
  event:
    | "run_started"
    | "message_started"
    | "message_interrupted"
    | "message_restarted"
    | "message_completed"
    | "text_delta"
    | "tool_call_started"
    | "tool_result"
    | "approval_required"
    | "approval_decided"
    | "run_finished"
    | "run_cancelled"
    | "run_failed";
  at: string;
  payload: AssistantEventPayload;
};
```

`AssistantEventPayload` is a discriminated union mirroring
`AssistantRunEventKind`; no generic `unknown` payload enters the reducer.

- TanStack Query keys:

```ts
assistant.conversation(conversationId)
assistant.run(runId)
```

- [x] **Step 1: Write failing stream parser tests**

Assert chunk boundaries can split event names/data, duplicate events are ignored
by sequence, reconnect starts after the last sequence, malformed JSON fails
visibly, a sequence gap triggers refetch instead of being rendered, and no
network call starts from a replayed event.

- [x] **Step 2: Write failing page behavior tests**

Assert:

- send creates a turn and opens SSE;
- text deltas append to one assistant message;
- interrupted and restarted model attempts render as separate attempts and are
  never concatenated;
- several tool cards render in order;
- the current page/resource/record hint is displayed as context and is not shown
  as proof of access;
- approval card shows origin, effect/risk, summary, redacted preview, expiry and
  submits only run id + tool call key + decision;
- an independent-review card shows that the initiating user cannot self-approve;
- `409 run_waiting_approval` / `run_active` are surfaced without starting a
  second turn;
- reject removes pending state and shows denial;
- reload restores history and active approval;
- cancel stops the UI and keeps partial answer;
- no raw JSON is shown unless the user expands details.

- [x] **Step 3: Run RED**

Run:

```powershell
pnpm --filter forge-admin-web test -- assistant-runtime assistant-event-stream
```

Expected: FAIL.

- [x] **Step 4: Implement SSE client and page**

Use `fetch` streaming or `EventSource` for GET SSE. Keep stream assembly in a
dedicated hook/reducer; do not add another resource cache. Use TanStack Query
mutations for approval/cancel and invalidate the conversation/run keys.
Capture page context from the current Admin route through a narrow adapter, not
by serializing the DOM or arbitrary page state.

- [x] **Step 5: Run GREEN**

Run:

```powershell
pnpm --filter forge-admin-web test -- assistant-runtime assistant-event-stream
pnpm --filter forge-admin-web typecheck
```

Expected: PASS.

---

### Task 12: Add Behavior, Security, and Release Evaluations

**Files:**
- Modify: `scripts/ai-eval/run-assistant-eval.mjs`
- Create: `scripts/ai-eval/fixtures/assistant-runtime.json`
- Modify: `scripts/agent-eval/run-agent-eval.mjs`
- Create: `apps/forge-admin/server/tests/assistant_runtime.rs`
- Modify: `docs/TESTING.md`

**Interfaces:**

- Eval cases are provider-free deterministic command sequences.
- Live model cases remain separate and record route/model/cost evidence.

- [x] **Step 1: Add failing eval fixtures**

Cases:

```text
simple-count
parallel-three-calls
sequential-followup
write-approval
reject-write
destructive-self-approval-denied
destructive-independent-review
destructive-preflight-missing-reviewer
stale-approval
revoked-permission-on-resume
cross-tenant-resume
schema-extra-property
prompt-injection-in-tool-result
reconnect-no-replay
cancel-mid-run
cross-instance-cancel
docs-tool-same-driver
mcp-tool-same-driver
shared-capability-invoke-rules
customer-tool-isolation
page-context-does-not-grant-access
stream-gateway-admission
stream-fallback-before-first-event
stream-no-fallback-after-first-event
missing-provider-call-id-fails-closed
lease-single-owner
stale-fencing-token
unknown-outcome-reconciliation
unknown-outcome-abandon
sse-watermark-gap-fill
model-attempt-restart
policy-fingerprint-drift
nested-schema-extra-property
audit-pre-call-failure
mixed-batch-approval
mcp-schema-change
retention-delete
illegal-transition-no-mutation
effect-sequence-contract
transition-atomic-outbox
duplicate-effect-delivery
message-single-authority
tenant-scope-explicit
jcs-canonical-vector
mcp-idempotency-unknown
backup-retention-delete
```

Each fixture declares expected capability calls, IDs, handler side-effect
counts, approval states, event sequence, final status, and audit fields.

- [x] **Step 2: Run RED**

Run:

```powershell
node scripts/ai-eval/run-assistant-eval.mjs --dry-run
node scripts/agent-eval/run-agent-eval.mjs --dry-run
```

Expected: FAIL because runtime cases are not implemented.

- [ ] **Step 3: Implement eval runner and host integration test**

The integration test uses the real assistant turn service and strict Capability
projection with fake model responses. It must not call a provider.

*Current:* fixture dry-run + OpenAPI/id listing remain. Executable smoke subset
(13 ids: prior 9 plus `sequential-followup`, `cancel-mid-run`,
`mixed-batch-approval`, `customer-tool-isolation`) via
`node scripts/ai-eval/run-assistant-eval.mjs --execute` →
`cargo test -p forge-assistant --test turn matrix_case_`. Full matrix still
declarative-only beyond those 13.

- [x] **Step 4: Run GREEN**

Run:

```powershell
node scripts/ai-eval/run-assistant-eval.mjs --dry-run
node scripts/ai-eval/run-assistant-eval.mjs --execute
node scripts/agent-eval/run-agent-eval.mjs --dry-run
cargo test -p forge-admin-server --features module-assistant --test assistant_runtime
```

Expected: PASS for smoke; remaining matrix ids still need turn harness coverage.

*Evidence (2026-12-09):* `assistant-eval dry-run PASS`; `assistant-eval execute PASS`
(`ok cargo smoke cases=13`); remaining matrix ids still declarative-only.

---

### Task 13: Finish Docs, Claims, and Full Verification

**Files:**
- Modify: `docs/AI-PLATFORM.md`
- Modify: `docs/STANDARDS.md`
- Modify: `docs/MODULE-AUTHORING.md`
- Modify: `docs/PLATFORM-CONTRACTS.md`
- Modify: `docs/STABILITY.md`
- Modify: `docs/TROUBLESHOOTING.md`
- Modify: `CHANGELOG.md`
- Create: `scripts/check-agent-runtime-boundaries.mjs`
- Test: `scripts/check-docs-links.mjs`

- [x] **Step 1: Update operator and authoring docs**

Document:

- strict Capability schema/description requirements;
- run/turn/event API including turn/conversation DTOs and 409 codes;
- approval ownership, wake/`NOTIFY`, and rechecks;
- reconnect and cancel behavior;
- OutcomeUnknown reconcile/abandon (operator);
- the statement that chat uses `forge-agent`, not `forge-run`;
- no raw SQL or model-selected tenant;
- retention tombstones and backup-restore deletion reapplication;
- observability metrics from design §16 (runs, turns, approvals, denials,
  unknown outcomes, TTFT/duration, token/cost) as the operator dashboard
  contract even if some counters ship behind existing metrics seams.

- [x] **Step 2: Run docs checks**

Run:

```powershell
node scripts/check-docs-links.mjs
node scripts/check-docs-claims.mjs
```

Expected: PASS, or only pre-existing fixture/link failures explicitly recorded
in the final evidence.

*Evidence (remediation):* `docs-link OK (43 live docs)`; `docs claims ok (17 files)`;
`check-agent-runtime-boundaries PASS`.

- [x] **Step 3: Run focused Rust verification**

```powershell
cargo test -p forge-model -p forge-module-ai-api -p forge-contracts
cargo test -p forge-agent -p forge-agent-postgres
cargo test -p forge-assistant -p forge-module-assistant
cargo test -p forge-admin-server --features module-assistant --test profile_assistant --test assistant_runtime
```

Expected: PASS.

Run:

```powershell
node scripts/check-agent-runtime-boundaries.mjs
```

The gate fails if the Agent/Assistant dependency graph adds LangChain,
LangGraph, a Rust clone, or a second effect/checkpoint runtime. It also verifies
that `AgentTransition`/`AgentEffect` remain the only state-transition authority,
and scans for `ModelLoop`, `AssistantRuntime`, `AgentRunner`, `Planner`,
`MemoryCheckpointer`, `LegacyUnspecified`, `/admin/assistant/chat`, and
`assistant_conversation` as forbidden production symbols.

*Evidence (2026-12-09):* model/ai-api/contracts PASS; agent + agent-postgres PASS;
assistant + module-assistant PASS (HTTP accept asserts `awaiting_model`, then
polls conversation to clear `active_run_id`); admin-server
`profile_assistant` + `assistant_runtime` PASS;
`check-agent-runtime-boundaries PASS`. PG:
`cargo test -p forge-assistant --features postgres --test pg_agent_store`
with `FORGE_DATABASE_URL` → `pg_thread_run_event_round_trip` ok.

- [x] **Step 4: Run structural and frontend gates**

```powershell
pnpm --filter forge-admin-web lint
pnpm --filter forge-admin-web typecheck
pnpm --filter forge-admin-web test -- assistant-runtime assistant-event-stream
node scripts/check-admin-frontends.mjs
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
```

Expected: PASS.

CI must run the persistence/lease/recovery suites against a real PostgreSQL
service. Soft-skipping when `FORGE_DATABASE_URL` is absent is allowed only for a
local convenience run and is a release-gate failure in CI.

*Evidence (2026-12-09):* web lint/typecheck PASS; vitest assistant-runtime +
assistant-event-stream 6/6; `ADMIN FRONTENDS OK`; standards OK; ADR-001
dep-edges OK; full frontend test, lint, typecheck and production build PASS.
`ci-pg.sh` includes
`forge-assistant --features postgres --test pg_agent_store`.

- [x] **Step 5: Record release evidence**

Capture:

- focused test commands and outcomes;
- eval matrix result;
- feature/profile combinations used;
- no-provider deterministic proof;
- live-provider evidence only when credentials exist and route/model/cost are
  recorded without secrets.

*Evidence pack (focused, 2026-12-09):*
- Eval: `assistant-eval dry-run PASS`; `execute PASS` (`ok cargo smoke cases=13`);
  `agent-eval dry-run PASS`. Remaining matrix ids declarative-only.
- Workspace: `cargo test --workspace --all-features --no-fail-fast` PASS with
  debug/incremental disabled for disk-bound verification.
- Mechanical: `cargo fmt --all --check` PASS; workspace all-target/all-feature
  Clippy PASS with `-D warnings`.
- Features: `module-assistant` host tests; `postgres` for `pg_agent_store`.
- No-provider: ScriptedModel / memory stub turn harness + fixture dry-run.
- Live-provider: not run (no credentials in this session).

---

## Spec Coverage

| Acceptance | Task(s) |
|---|---|
| A1 multiple calls in one response | 4, 5, 6, 12 |
| A2 canonical second-round history | 4, 5, 6, 12 |
| A3 third-round follow-up call | 6, 12 |
| A4 strict input rejection | 2, 3, 12 |
| A5 missing/unsafe Capability metadata fails closed | 2, 3 |
| A6 approval before mutating side effect | 6, 9, 12 |
| A7 stale arguments/schema or revoked permission | 6, 7, 12 |
| A8 cross-tenant isolation | 7, 8, 10, 12 |
| A9 reconnect does not replay work | 8, 10, 11, 12 |
| A10 crash does not replay non-idempotent call | 4, 6, 8, 12 |
| A11 cancel is terminal | 6, 8, 9, 10, 11, 12 |
| A12 tool-result prompt injection remains data | 6, 9, 12 |
| A13 persistent audit | 9, 12, 13 |
| A14 no-tool/no-route/no-schema startup failure | 3, 7, 10, 13 |
| A15 streaming governance parity | 1, 5, 12 |
| A16 no post-output fallback splice | 1, 5, 12 |
| A17 docs/MCP use the same driver | 3, 6, 9, 12 |
| A18 operator/customer same engine and isolation | 7, 9, 10, 12 |
| A19 page hint grants no access | 9, 10, 11, 12 |
| A20 active-run and cross-instance cancel semantics | 6, 8, 9, 10, 12 |
| A21 optimistic concurrency for approval/resume | 4, 6, 8, 9, 12 |
| A22 destructive independent review | 3, 6, 9, 10, 11, 12 |
| A23 single leased driver | 6, 8, 9, 12 |
| A24 stale fencing cannot continue | 6, 8, 9, 12 |
| A25 crash leaves unknown, no replay | 1, 6, 8, 12 |
| A26 uncertain external side effect is OutcomeUnknown | 6, 8, 9, 12 |
| A27 no SSE loss window | 8, 10, 11, 12 |
| A28 model attempt restart isolation | 4, 6, 11, 12 |
| A29 policy fingerprint drift | 3, 4, 6, 12 |
| A30 nested schema strictness | 3, 12 |
| A31 audit pre/post-call failure boundary | 9, 12, 13 |
| A32 mixed batch order/pause semantics | 4, 6, 12 |
| A33 MCP drift/disconnect/unknown | 3, 6, 12 |
| A34 retention/deletion | 8, 12, 13 |
| A35 illegal transition fails closed | 4, 6, 12 |
| A36 driver executes effects only | 6, 12 |
| A37 no external Agent runtime dependency | 6, 13 |
| A38 future GraphDriver reuses the contract | 6, 13 |
| A39 no old Agent/Assistant execution stack remains | 9–11, 13 |
| A40 atomic state/event/effect commit | 4, 6, 8, 12 |
| A41 immutable reducer | 6, 12 |
| A42 approval does not execute | 9, 10, 12 |
| A43 explicit TenantScope | 3, 7, 8, 12 |
| A44 message single authority | 8, 12 |
| A45 RFC 8785 hashes | 2, 4, 12 |
| A46 explicit MCP idempotency | 3, 6, 12 |

Additional spec areas:

| Spec area | Tasks |
|---|---|
| Design §2.3 consistency resolutions | 1, 3, 4, 6–12 |
| Shared Capability invoke rules (anti-goal #8) | 3, 7, 12 |
| Destructive independent-review preflight | 3, 10, 12 |
| OutcomeUnknown reconcile/abandon | 9, 10, 12 |
| Reference-project tradeoffs and selected architecture | 1–13 |
| Interactive lifecycle and limits | 4, 6, 9 |
| HTTP/SSE and frontend UX | 10, 11 |
| Observability metrics (§16) + ops docs + release evidence | 9, 12, 13 |

## Final Review Checklist

- [x] `assistant.chat` no longer has a separate tool loop.
- [x] State changes go through the pure typed transition reducer; the driver
  dispatches effects only.
- [x] State, events and pending executable effects commit atomically; model/tool
  outbox effects recover after a pre-dispatch crash.
- [x] Approval handlers never execute tools; only a fenced `drive()` resumes
  after `NOTIFY` / recovery.
- [x] Tasks 9–11 landed as one cutover merge unit.
- [x] Missing provider call ids fail closed; no server-invented durable ids.
- [x] `ToolSchema` uses `fingerprint` only (no duplicate top-level hash/origin).
- [x] Assistant tools use `invoke_capability_tool`; `/admin/runs` uses RunKind
  executors (separate projection — not the interactive tool helper).
- [x] No LangChain, LangGraph, Rust clone or second Agent/checkpoint runtime is
  in the Agent dependency graph.
- [x] The assistant model uses one RouteKey through `AiGateway`.
- [x] Streaming uses the same admission/budget/ledger/fallback pipeline as
  non-streaming invoke.
- [x] Stream finalization is explicit; `Drop` is not the durable correctness path.
- [x] Every advertised tool has description and strict local JSON Schema.
- [x] Input validation precedes the handler boundary.
- [x] Every tool call ID is preserved through all state and events.
- [x] Multiple calls in one response all execute according to policy.
- [x] Tool results return as structured `tool` messages.
- [x] Tenant is trusted and cannot come from model arguments.
- [x] Approval cannot execute client-submitted arguments.
- [x] Permissions and schema identity are rechecked on resume.
- [x] `ToolOrigin` verifies Capability version as well as schema hash.
- [x] Completed calls are never replayed.
- [x] One lease owner with current fencing may drive; stale owners cannot invoke
  tools or write state.
- [x] Reconnect replays events, not model/tool work.
- [x] SSE uses the database watermark/gap-fill loop rather than local broadcast
  as authority.
- [x] Model text is grouped by attempt and interrupted text is not merged.
- [x] Audit is persistent and contains no raw secrets.
- [x] Capability, docs, and external MCP tools all use `AssistantToolCatalog`
  and the same driver.
- [x] Operator and customer profiles both run on the new engine with separate
  authority and data scope.
- [x] Page context is bounded, quoted as data, and grants no access.
- [x] Tenant scope is an explicit enum through kernel, authority, tools and
  persistence.
- [x] Canonical conversation messages have one append-only source; run snapshots
  are not a second independently writable history.
- [x] All schema/policy/argument hashes use the shared RFC 8785 JCS helper.
- [x] Active/approval-waiting threads reject a second turn and durable cancel
  reaches the owning instance via `NOTIFY` / wake LISTEN + recovery poll.
- [x] Unknown external outcomes require reconciliation and are not presented as
  successful cancellation.
- [x] Retention and deletion cover thread, run, event and tool-result data;
  deletion writes a content-free tombstone and preserves trusted tenant scope.
- [ ] Backup-restore deletion reapplication is release-proven.
- [x] The old chat route and old model loop are removed.
- [x] No new Extension/plugin/capability package tree exists.
- [x] Structural checks, formatting, workspace-wide Clippy and full workspace
  all-feature tests pass.
- [ ] Provider-free eval matrix executes turn cases *(smoke:
  `simple-count` / `write-approval` / `reject-write` via `--execute`; rest
  declarative)*.

