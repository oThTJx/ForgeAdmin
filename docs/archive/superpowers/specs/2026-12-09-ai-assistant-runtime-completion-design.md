> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Forge AI Assistant Runtime Completion Design

**Status:** Revised after architecture + plan consistency review; awaiting implementation approval  
**Date:** 2026-12-09  
**Owner:** AI Assistant + Capability Runtime  
**Depends on:** ADR-021, ADR-022, ADR-025, ADR-026  
**Related prior design:** `2026-12-04-ai-native-foundation-design.md`

## 1. Intent

Forge already describes the right platform shape: a business capability is
declared once, carried by a Module Contribution, and projected through HTTP,
Admin, MCP, and Agent Tool surfaces. The assistant should be the natural-language
entry point to those same capabilities, never a second business runtime.

This design closes the gap between that intended architecture and the current
operator/customer assistants. The goal is not to add more AI concepts or copy a
workflow engine. The goal is to make one assistant turn:

1. understand the request;
2. select zero, one, or several authorized capabilities;
3. validate exact inputs;
4. execute through the same identity, policy, idempotency, and audit rules as
   every other projection;
5. feed structured results back to the model;
6. continue reasoning until the task is complete;
7. pause safely when confirmation is required; and
8. survive disconnects and restarts without repeating side effects.

The resulting product remains a Rust-native, composable Admin platform whose
assistant is useful, inspectable, and safe under real business data.

## 2. Executive Assessment

The existing foundation is stronger than the attached review assumed:

- Capability descriptors, atomic bindings, catalog preflight, effect classes,
  permission demands, idempotency classes, approval gates, tool ledgers,
  checkpoints, and durable business runs already exist.
- The non-streaming unified model gateway already provides routing,
  tool-capability checks, credentials, budgets, invocation records, retries, and
  one RouteKey boundary. The streaming path does not yet have parity.
- The current `forge-agent` and `forge-agent-rig` tests prove state-machine,
  approval, checkpoint, stream ordering, and no-replay behavior.

The problem is integration, not missing framework vocabulary:

- `assistant.chat` still uses the separate `forge-assistant` model loop.
- That loop keeps only the first tool call from a model response.
- Tool call IDs are discarded, so results cannot be matched to calls.
- Tool results are appended as ordinary text turns and the next model call sees
  a flattened prompt, not an assistant `tool_calls` message followed by `tool`
  messages.
- Tool definitions advertise only names and `additionalProperties: true`.
- Capability metadata contains schema references, not the schema documents
  needed by the model and runtime validator.
- `CapabilityInvokeContext` does not carry tenant, and the assistant constructs
  `ModuleContext` with `tenant: None`.
- Assistant audit is an in-process vector.
- Approval confirmation is client-resubmitted tool state, and a chat reload
  loses the in-flight run.
- The current tests are green because they prove the implemented behavior, not
  the required protocol.

## 2.1 Review Corrections

A second review of the running code found four additional blockers that the
first draft understated:

1. `UnifiedModelGateway::stream` currently resolves only the first route target
   and bypasses the admission, budget, invocation, attempt-ledger, fallback,
   prompt-snapshot, and cost paths used by `invoke`. A token-streaming assistant
   built directly on today's `stream` would therefore create a second,
   less-governed model path inside the same gateway.
2. Replacing the assistant loop without porting docs/KB and external MCP tool
   sources would regress existing capabilities. All sources must project the
   same typed tool contract and use the same driver.
3. The operator and customer assistants currently share the old runtime. The
   cutover must migrate both profiles, otherwise the old engine remains alive.
4. `AgentMessage.role` as an arbitrary string, FNV argument hashing, untyped run
   event payloads, and tenant checks performed only in application memory do
   not meet the security and evolvability bar for durable approval state.
5. The existing durable `/admin/runs` trigger also passes `tenant: None`; the
   same trusted-tenant extraction must be applied there so business runs and
   interactive runs do not diverge.

These findings are incorporated below and in the implementation plan.

## 2.2 Development-Stage Cutover Policy

Forge is under active development. This work is a clean cutover, not a
compatibility migration:

- `AGENT_RUN_FORMAT` is the new format only; old versions are rejected, not
  migrated;
- there is no `LegacyUnspecified` tool origin and no boolean-approval fallback;
- the old assistant loop, old conversation store, old chat route, old tests and
  old UI client are deleted in the same cutover;
- `AgentRunner` / `Planner` / `MemoryCheckpointer` are not kept as a second
  execution API;
- schema-less production tool constructors are removed; test fixtures must still
  carry a valid `ToolSchema`/fingerprint;
- `forge-agent-rig` is not retained if it is not used by the product; its
  conformance coverage is replaced by the new driver suite;
- old dev database tables may be dropped; no data backfill is provided;
- a build containing both the old and new Agent execution paths is a failure.

This removes the cost and ambiguity of maintaining two state models, two
approval stores and two tool protocols during development.

## 2.3 Consistency Resolutions (post plan review)

These resolutions override any earlier wording in this design or the plan that
conflicts with them:

| Topic | Resolution |
|---|---|
| `ToolSchema` wire shape | Carries `fingerprint: ToolContractFingerprint` (`schema_hash`, `policy_hash`, `origin`) plus `approval`. No duplicate top-level `schema_hash` / `origin` fields. |
| Missing provider call ids | Fail closed on a completed model response. Streaming fragments may omit ids until the final assembled response; inventing durable call ids is forbidden. |
| Effect dispatch | One leased `drive()` loop owns the run. It commits `TransitionResult` (state + events + outbox) then claims and executes its own outbox rows. There is no second competing effect worker. |
| Approval wake | HTTP approval only CAS-writes the decision/event and `NOTIFY`s `assistant_run_wake` for that `run_id`. Resume happens only when a process acquires the lease and claims pending outbox / continues `drive()`. |
| Product cutover | Tasks that delete the old loop, replace HTTP, and replace the Admin UI land as **one merge unit**. A branch that deletes the old engine without the new routes/UI is a failed cutover. |
| Shared Capability rules | Interactive assistant tools call `invoke_capability_tool` for authz, schema, idempotency, approval gate, and audit ordering. Durable `/admin/runs` uses `RunKindContribution` executors (`forge-run`) — a separate projection, not the interactive tool path. |
| Destructive preflight | Profile enablement of a Destructive tool without a configured independent-reviewer path fails closed at startup/preflight. |

## 3. Reference Project Review

| Project | Strong pattern worth adopting | Boundary for Forge |
|---|---|---|
| NocoBase | Server-resolved page references; references never grant access; current identity and current authorization are rechecked; business actions explicitly distinguish queries, advice, and writes. | Do not copy its authorization model or its coding-agent/runner surface. Forge capabilities remain Contribution-carried contracts. |
| AdminForth | Agent and human use the same business path and permissions; read-only mode; destructive tools require confirmation; approval previews use business labels; debug traces distinguish agent actions in audit; timeout error tells the model a write may still complete. | Do not add a TypeScript MCP server as a second business authority. Forge projects the existing `CapabilityCatalog`. |
| ApeAdmin | Background chat runs, persisted partial output, stop/resume behavior, reconnect snapshots, tool audit, and multiple tool calls per model round. | Do not use process-local buffers as the only run state. Forge needs durable run state and event replay. |

The common lesson is:

> The assistant is another authorized caller of business capabilities. Its run
> state and UX may be specialized, but its business execution may not be.

LangChain and LangGraph are treated the same way: as design references, not
framework dependencies. LangGraph's useful ideas are state, transition,
checkpoint, interrupt/resume, durable execution and ordered events. Forge
implements those ideas with Rust enums, PostgreSQL transactions, leases and
Capability policy. It does not import Chain/Memory/Retriever/Runtime abstractions
that would compete with `AiGateway`, `Capability` or `forge-run`.

## 4. Goals

1. Replace the separate assistant model loop with the existing `forge-agent`
   state machine and the unified `AiGateway`.
2. Support multiple tool calls in one model response and repeated
   model → tool → model rounds.
3. Preserve model tool-call IDs and feed structured tool results back using the
   canonical chat protocol.
4. Derive tool definitions from Capability metadata, including a human-readable
   description and a strict input JSON Schema.
5. Validate tool input before any handler side effect and validate structured
   output when an output schema is declared.
6. Carry trusted user, tenant, actor, run, deadline, and idempotency context
   through every capability invocation.
7. Persist interactive runs, approval state, tool execution claims, events, and
   conversation history in PostgreSQL.
8. Make approval server-authoritative and bound to one run and one tool call.
9. Provide SSE progress with sequence-based reconnect and explicit cancel.
10. Add security and behavior evals that fail when multi-call, resume, schema,
    tenant, or approval guarantees regress.
11. Make streaming model use the same routing, admission, budget, invocation,
    attempt, fallback, and cost semantics as non-streaming invocation.
12. Migrate operator and customer profiles to the same agent engine and typed
    tool-source contract without regressing docs/KB or external MCP tools.
13. Make state transitions and execution effects explicit Rust enums with a
    deterministic reducer, while leaving graph/subgraph execution as a future
    extension over the same contract.

## 5. Non-Goals

- A visual workflow builder or a second workflow runtime.
- Free SQL, LLM-generated SQL, LLM-generated HTTP routes, or LLM-authored
  authorization decisions.
- A vector database or a second knowledge store.
- Autonomous memory writes or cross-tenant memory.
- Native code execution or an unrestricted shell tool.
- Dynamic plugin/ABI loading.
- Replacing TanStack Query with a second frontend resource cache.
- Copying NocoBase's page UI tree or AdminForth's MCP plugin package.
- Importing LangChain/LangGraph or a Rust clone as the Agent runtime.
- A runtime graph/DSL, subgraph executor, multi-agent swarm, or time-travel UI;
  the typed transition/effect seam is reserved for those later capabilities.

## 6. Anti-Goals

The design fails if any of the following is true:

- an assistant tool bypasses Capability authorization, idempotency, approval, or
  audit;
- the model can choose a tenant, actor, or policy;
- a tool call can execute after its arguments, schema, identity, or permission
  changed;
- a reconnect or restart replays a completed write;
- a tool result is inserted into the system prompt as trusted instructions;
- an unknown tool or malformed argument reaches a handler;
- a mutating capability is offered to the model without a valid approval path;
- the assistant and durable business runs implement separate Capability
  execution rules.

## 7. Approaches Considered

### A. Point-Fix the Existing Assistant Loop

Keep `forge-assistant::model_loop`, add tool IDs, loop several times, and inject
the full JSON schema into the prompt.

Benefits:

- smallest initial diff;
- existing UI can stay mostly unchanged.

Rejected because it preserves two execution engines, loses durable run state,
and makes approval/reconnect a collection of local patches. It also leaves the
business run runtime disconnected from the interactive runtime.

### B. Platform-First Rewrite Around a New Universal Executor

First build a new executor for every projection, then port Admin, HTTP, MCP, and
the assistant.

Benefits:

- strongest theoretical uniformity;
- ideal long-term contract boundary.

Rejected for this iteration because it is a large, cross-cutting migration with
high security and delivery risk. Current Capability bindings already own
authorization inside module handlers; adding a second execution layer before
proving the assistant path would increase duplication and delay useful evidence.

### C. Incremental Runtime Convergence

Use the existing `forge-agent` state machine and unified model gateway for the
interactive assistant. Extend only the Capability fields needed by AI:
description, schema document, and trusted tenant context. Keep business handlers
typed and keep `forge-run` for long-lived business runs.

Benefits:

- one interactive execution engine, not two;
- reuses tested ledger/approval/checkpoint primitives;
- keeps one Capability source of truth;
- limits new dependencies and blast radius;
- produces security evidence before any broader executor refactor.

Selected. A future universal executor can replace the projection-local invoke
helper after this design proves the common behavior and contracts.

## 8. Target Architecture

```text
Operator UI
  └─ POST message / GET SSE events / approve / cancel
       │
       ▼
forge.module.assistant
  ├─ AssistantTurnService
  │    ├─ load persisted conversation messages
  │    ├─ create or resume one AgentRunState
  │    └─ append structured run events
  ├─ InteractiveAgentDriver
  │    ├─ model stream
  │    ├─ multi-call tool execution
  │    ├─ approval pause/resume
  │    └─ deadline / iteration / token limits
  ├─ AssistantToolCatalog
  │    ├─ Capability sources (strict contract)
  │    ├─ docs/KB source
  │    └─ external MCP sources
  └─ Persistence
       ├─ forge_agent_runs / tool claims
       ├─ assistant_thread
       └─ assistant_run_event
            │
            ▼
forge-agent contracts + driver
  ├─ typed state
  ├─ pure transition reducer
  ├─ explicit effects
  ├─ checkpoints / recovery
  └─ future GraphDriver seam
            │
            ▼
CapabilityBinding
  ├─ permission + scope policy
  ├─ input/output schema validation
  ├─ effect + approval
  ├─ idempotency
  ├─ typed Module handler
  └─ persistent audit
            │
            ▼
Business data
```

`forge-run` remains the durable business-run abstraction for long investigations,
reports, and review workflows. An interactive chat turn is an `AgentRunState`,
not a business workflow. Both execute the same Capability contracts.

## 9. Locked Decisions

| ID | Decision |
|---|---|
| D1 | Operator and customer assistants use `forge-agent::AgentRunState` as the only interactive agent state machine. |
| D2 | The assistant model boundary is `forge_module_ai_api::AiGateway`; product code never names a provider model. |
| D3 | Capability metadata carries the actual input/output JSON Schema document needed by projections. A schema reference without a resolvable document is insufficient for Agent projection. |
| D4 | A capability exposed as an assistant tool must have one stable id, version, non-empty description, and strict top-level object input schema. Missing metadata fails startup for an allowlisted tool. |
| D5 | Tool-call IDs are preserved end to end: provider response, durable run state, ledger, event stream, approval, and tool-result message. |
| D6 | Tenant is a trusted server-side field in `CapabilityInvokeContext`; no model or request body may set it. |
| D7 | Approval is identified by `run_id + tool_call_key`; the client never resubmits the proposed arguments. |
| D8 | Before executing an approved call, authorization and schema identity are checked again. |
| D9 | Interactive run and event state is durable in PostgreSQL. Process-local buffers are an optimization, never the source of truth. |
| D10 | A typed page-context hint is included in scope but remains untrusted data. A record id, filter, or page snapshot never grants access; the Capability handler reauthorizes the operation. |
| D11 | `AiGateway::stream` must be made semantically equivalent to `invoke` for routing, admission, budgets, invocation/attempt ledgers and cost before the assistant depends on it. |
| D12 | Operator and customer assistants use the same interactive engine and differ only by profile, authority, tool sources, policy scope and surface. |
| D13 | Durable message roles, tool origins, decisions and event payloads are typed enums/newtypes; security-sensitive hashes use SHA-256 over RFC 8785 JCS bytes. |
| D14 | Every configured tool source, including docs and external MCP, implements the same tool contract and execution driver. No source keeps a private loop. |
| D15 | Mutating/external actions require confirmation by the initiating actor; destructive actions require an independent reviewer and cannot be self-approved. |
| D16 | One live Run has exactly one leased driver. CAS prevents stale writes; a monotonic fencing token prevents an expired driver from executing further model/tool work. |
| D17 | Stream and invocation completion use explicit async finalization plus durable recovery. `Drop` is never treated as a durable finalizer. |
| D18 | A tool contract fingerprint covers schema, permission, effect, approval, idempotency and origin; Capability version is not the only drift guard. |
| D19 | Events are read from PostgreSQL as the source of truth using a watermark/gap-fill loop. Process-local broadcast is only a wake-up optimization. |
| D20 | Model text is grouped by durable model attempt, so interrupted and restarted streams never concatenate as one answer. |
| D21 | LangChain/LangGraph are design references only. Forge state, transitions, effects, checkpoints and recovery remain native Rust contracts; no external Agent Runtime is a dependency. |
| D22 | A persisted state transition and its pending executable effects are committed atomically. State and Event/Outbox cannot diverge. |
| D23 | The reducer is pure: `reduce(&state, transition) -> TransitionResult`; it never mutates the input or performs I/O. |
| D24 | Approval submission only records a decision and event. Tool execution resumes only through a leased driver. |
| D25 | Tenant scope is `TenantScope::{SingleTenant, Tenant(TenantId)}`; `None` is not an implicit scope. |
| D26 | Conversation messages have one canonical append-only source. Run state keeps an execution snapshot, and thread metadata does not duplicate the full message body. |
| D27 | Security hashes use one shared RFC 8785 JCS implementation. Crates do not implement independent canonical JSON variants. |
| D28 | Effect Outbox contains only external executable effects (currently model and tool calls). Events, wait states and completion are state projections, not outbox jobs. |

## 10. Contract Changes

### 10.1 Capability Descriptor

Extend the existing descriptor without creating a second catalog:

```rust
pub struct CapabilityDescriptor {
    // existing fields...
    pub description: String,
    pub input: Option<SchemaRef>,
    pub output: Option<SchemaRef>,
}

pub struct SchemaRef {
    pub id: String,
    pub version: semver::Version,
    pub checksum: String,
    pub document: serde_json::Value,
}
```

`SchemaRef::inline(id, version, document)` computes a deterministic SHA-256
checksum over RFC 8785 JCS bytes. The document is required; there is no
external-reference-only compatibility variant.

The descriptor format is intentionally breaking. Older documents that lack a
description or inline document are rejected during decode/validation. This is a
development-stage cutover, not a schema migration.

Agent-visible input schemas must:

- declare JSON Schema draft 2020-12;
- be `"type": "object"`;
- define top-level `properties`;
- set `"additionalProperties": false`;
- declare every required field;
- use enums or bounded primitives where applicable.

Every nested object node is strict by default. A deliberate typed map may use an
object-valued `additionalProperties` schema, but it must not accept arbitrary
unconstrained data. Schema validation uses the full `jsonschema` engine; manual
recursive key checks are forbidden.

Projection limits: schema document 256 KiB, nesting depth 32, property count
1,024, pattern length 2,048, and no remote `$ref`. Local `$ref` is resolved only
within the same schema document.

The descriptor builder exposes `.description(...)` and `.input_schema(...)` /
`.output_schema(...)` convenience methods.

### 10.2 Capability Invocation Context

```rust
pub enum TenantScope {
    SingleTenant,
    Tenant(TenantId),
}

pub struct CapabilityInvokeContext {
    pub identity: Identity,
    pub tenant: TenantScope,
    pub trace_id: Option<String>,
    pub run_id: Option<String>,
    pub tool_call_key: Option<String>,
    pub idempotency_key: Option<String>,
}
```

`ModuleContextBridge` copies `tenant` and never reconstructs it from
untrusted tool arguments.

### 10.3 Agent Messages

`AgentMessage` must preserve assistant tool calls:

```rust
pub enum AgentRole {
    System,
    User,
    Assistant,
    Tool,
}

pub struct AgentMessage {
    pub role: AgentRole,
    pub content: String,
    pub name: Option<String>,
    pub tool_call_id: Option<String>,
    #[serde(default)]
    pub tool_calls: Vec<PendingToolCall>,
}

pub struct ToolCallKey(String);

pub struct PendingToolCall {
    pub tool_call_key: ToolCallKey,
    pub provider_call_id: String,
    pub name: String,
    pub arguments: serde_json::Value,
    pub schema_hash: String,
    pub approval: AgentApprovalPolicy,
    pub origin: ToolOrigin,
}
```

This allows a durable run to reconstruct exactly:

```text
assistant(content + tool_calls)
tool(tool_call_id = first call)
tool(tool_call_id = second call)
assistant(final answer)
```

`AGENT_RUN_FORMAT` is fixed at the new format (`2`). Version 1 documents are
rejected; the new format includes complete tool calls, origins, fingerprints,
attempts and approval metadata from creation.

`ToolSchema` carries the approval policy and a single contract fingerprint:

```rust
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
```

This is projection metadata derived from the Capability effect. It is not an
authorization decision; execution-time checks remain authoritative.

`PendingToolCall` copies `schema_hash`, `origin`, and approval policy from the
advertised `ToolSchema.fingerprint` / `approval`, so approval and resume verify
both schema text and semantic version. A schema checksum alone cannot detect a
Capability version bump whose schema text stayed unchanged.

`provider_call_id` is what the assistant tool-call message and returned `tool`
message use. `tool_call_key` is the Forge-owned durable key and includes the
model turn; approval, ledger, event and tool-result correlation use
`tool_call_key`.
Provider call-id reuse across turns therefore cannot collide.

`schema_hash` is SHA-256 over RFC 8785 JCS bytes containing the tool name,
description, input schema and optional output schema. Changing a description is a
contract change because it changes model selection behavior. `policy_hash` covers
permission demands, effect class, approval policy, idempotency and origin.

No legacy origin exists. A run without a complete tool origin / fingerprint is an
invalid run and cannot be loaded.

Capability `ApprovalRequirement` maps to `AgentApprovalPolicy` exactly once at
projection time:

| ApprovalRequirement | AgentApprovalPolicy |
|---|---|
| None / Read-only path | `None` |
| Confirm / Mutating or External | `ConfirmByActor` |
| IndependentReview / Destructive | `IndependentReview` |

Resume and approval use the durable `PendingToolCall.approval` and fingerprint;
live catalog `ApprovalRequirement` is re-projected and must still match.

### 10.4 Tool Projection

```rust
pub struct CapabilityTool {
    pub definition: ToolDefinition,
    pub effect: EffectClass,
    pub approval: ApprovalRequirement,
    pub idempotency: IdempotencyClass,
}
```

`ToolContractFingerprint` is defined in §10.3 and stored on `ToolSchema`.

Projection rejects:

- unknown Capability ids;
- Event capabilities;
- missing description;
- missing or non-object input schema;
- schema checksum drift;
- Destructive capabilities without required idempotency;
- mutating/external/destructive capabilities without an approval path.

Frozen diagnostics:

```text
PROJECTION_SCHEMA_MISSING
PROJECTION_SCHEMA_INVALID
PROJECTION_SCHEMA_UNSAFE
PROJECTION_SCHEMA_DRIFT
PROJECTION_APPROVAL_REQUIRED
PROJECTION_IDEMPOTENCY_REQUIRED
```

`policy_hash` covers permission demands, effect class, approval policy,
idempotency and origin. `schema_hash` covers name, description, input schema and
output schema. The durable tool contract stores the combined fingerprint.
Resume rejects a mismatch even if the Capability version was not bumped
correctly.

### 10.5 Tool Source Contract

Capability, docs/KB and external MCP tools converge on one projection shape:

```rust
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
    pub run_id: RunId,
    pub tool_call_key: ToolCallKey,
    pub idempotency_key: IdempotencyKey,
    pub trace_id: String,
    pub deadline_unix_ms: Option<u64>,
    pub cancellation: Cancellation,
    pub profile_id: String,
    pub audience: Audience,
}
```

`AssistantToolCatalog` builds from all profile-enabled sources, rejects duplicate
tool names before model exposure, and constructs one async `ToolRegistry`.
Capability sources additionally validate Capability metadata and pass a trusted
`CapabilityInvokeContext`. Docs and external MCP sources provide strict local
schemas and use the same approval, timeout, result-cap, ledger and event path.
External MCP names remain namespace-qualified.

The driver constructs `ToolExecutionContext` once. A source converts it to its
own adapter context but may not reconstruct identity, tenant, idempotency,
deadline or cancellation from model arguments.

External MCP source governance includes:

- server id, endpoint/config version and credential scope;
- namespace-qualified tool name;
- per-server rate limit, timeout and result-size limit;
- explicit remote idempotency capability; `Unknown` is never treated as safe to retry;
- remote schema/contract fingerprint pinned for the run;
- tool-removed or permission-revoked fail-closed behavior;
- connection loss classified as unknown when the remote outcome is unknowable.

### 10.6 Model Protocol

The gateway request is built from structured messages:

- system: profile, identity summary, fixed context, untrusted-data boundary;
- historical user/assistant/tool messages;
- current user message;
- assistant tool calls with stable IDs;
- tool results keyed by the same IDs;
- `ToolSpec.parameters` from the Capability input schema.

The model response may contain several tool calls. Each call becomes a
`PendingToolCall` with the advertised `schema_hash`, `origin`, and approval flag.
Unknown names, missing IDs, duplicate IDs, origin/version drift, or schema drift
fail closed. Streaming adapters may buffer tool-call fragments that temporarily
omit a provider call id while the response is incomplete; the assembled
`ModelCompleted` / `stream_complete` terminal response must still present a
non-empty `provider_call_id` for every call. Server-invented durable call ids are
forbidden.

Calls execute in provider order. Forge does not claim that calls are independent
or safe to parallelize without a dependency contract; concurrent execution is
deferred rather than inferred.

Batch rules:

1. A call that requires approval pauses the batch before that call executes.
2. Already completed read results remain in history.
3. Undecided calls stay pending; no later call in the batch executes.
4. Approval decisions are applied one call at a time.
5. After each approval, permission, tenant, fingerprint and expiry are rechecked.
6. A rejected call produces a structured denial tool result.
7. After all approval-required calls are resolved, execution resumes in provider
   order; calls after a terminal unknown outcome do not execute.

Tool errors are classified:

| Error | Behavior |
|---|---|
| Input/schema failure | no handler; return structured validation error to model |
| Permission denial | no handler; return generic denial to model and audit |
| Business validation error | no side effect assumed; return safe structured error to model |
| Transient network error | retry only when the tool is explicitly idempotent and policy allows |
| Timeout/outcome unknown | stop the batch, mark unknown, require reconciliation before retry |
| Handler internal error | infer certainty from ledger; unknown remains unknown |
| Output-schema violation | terminally fail run; never auto-retry |

Tool execution status:

```text
Prepared
InFlight
Succeeded
Failed
Unknown
Reconciled
```

Run status adds `OutcomeUnknown`. Reconciliation metadata records who/when
resolved it and the authoritative result or no-effect decision.
An `OutcomeUnknown` run remains the thread's active run until it is reconciled,
explicitly abandoned, or cancelled with the uncertainty disclosed.

The same request and response shapes are used by the streaming path. Streaming
may emit text deltas before the final model response, but tool execution starts
only after the provider emits a completed response with fully assembled calls.

### 10.6.1 Model Attempts

```rust
pub struct ModelAttempt {
    pub run_id: RunId,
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
```

An incomplete attempt is persisted as interrupted/outcome-unknown by recovery.
Retry uses a new attempt id. Events:

```text
message_started
text_delta
message_interrupted
message_restarted
message_completed
```

Frontend assembly is keyed by `attempt_id`. Partial text from an interrupted
attempt is shown as an interrupted attempt, never merged into the replacement
answer. Completed model turns are not re-executed.

### 10.7 Streaming Gateway Parity

The streaming path is not an optimization shortcut. It must preserve:

- RouteKey resolution against the same control-plane snapshot;
- provider capability checks including tools;
- connection, credential and deployment admission;
- tenant budget reservation and settlement;
- ordered target fallback and credential exclusion;
- prompt snapshot identity;
- invocation and attempt ledger rows;
- token/cost accounting;
- cancellation and terminal status.

Fallback is permitted only before the first adapter event of any kind is
accepted, including a text delta or tool-call delta. After that point, switching
providers would splice incompatible output or partial tool arguments and is
forbidden. Cancellation after a write-capable tool call has started is reported
as an unknown/possibly completed outcome, never as a safe retry.

## 10.8 State / Transition / Effect Protocol

`forge-agent` is a typed state machine, not an implicit `while` loop and not a
wrapper around an external graph runtime:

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

pub enum AgentEffect {
    CallModel(ModelRequest),
    ExecuteTool(ToolCall),
}

pub struct TransitionResult {
    pub next_state: AgentRunState,
    pub effects: Vec<AgentEffect>,
    pub events: Vec<AgentEvent>,
}

pub struct PendingEffect {
    pub effect_id: EffectId,
    pub run_id: RunId,
    pub transition_version: u64,
    pub sequence: u64,
    pub effect: AgentEffect,
    pub status: EffectStatus,
}

pub enum EffectStatus {
    Pending,
    InFlight,
    Succeeded,
    Failed,
    Unknown,
}
```

The pure reducer is the only authority for moving state:

```rust
pub fn reduce(
    state: &AgentRunState,
    transition: AgentTransition,
) -> Result<TransitionResult, AgentTransitionError>;
```

Rules:

1. the reducer takes an immutable state and never performs I/O;
2. illegal transitions fail without mutation or effect creation;
3. every accepted transition returns the complete next state, events and
   external effects;
4. driver code persists `TransitionResult` atomically before dispatching an
   effect; it never mutates state directly;
5. tool effects are only Capability/ToolSource calls;
6. model effects are only `AiGateway` calls;
7. events, approval waits, finish and cancellation are state/event outputs, not
   outbox effects;
8. outbox rows are created only from `effects`;
9. state/effect values remain inline Rust enums, not a JSON graph DSL;
10. a future `GraphDriver` reuses this reducer and transition contract rather
   than creating a second runtime.

Effect dispatch ownership:

```text
reduce → TransitionResult { next_state, events, effects }
  → save_fenced(state + events + PendingEffect outbox) in one transaction
  → same leased drive() loop claims the next Pending outbox row
  → execute CallModel / ExecuteTool
  → finish_effect
```

`claim_next_effect` / `finish_effect` are methods on the store used **by the
lease-owning `drive()` loop**, not a second competing worker process. Crash
recovery re-acquires the lease and continues the same claim loop. Approval
submission never claims or executes outbox effects.

Reducer `AgentEvent` values are domain outputs. The assistant module maps each
accepted `AgentEvent` into a durable `AssistantRunEvent` / SSE kind before
append. `AgentStreamEvent` (if used inside `forge-agent`) is an ephemeral
driver-facing alias and is never a second source of truth beside
`assistant_run_event`.

This deliberately borrows the useful LangGraph separation between state,
transition, persistence and human interruption, while keeping Forge's
Capability authorization and PostgreSQL recovery model authoritative.

## 11. Interactive Run Lifecycle

```text
AwaitingModel
  ├─ text only ───────────────────────────────► Done
  └─ tool calls
       ├─ no approval required ────────────────► AwaitingTools
       └─ approval required ───────────────────► AwaitingApproval
                                                    │
                                                    ├─ deny ──► AwaitingTools (tool-result denial)
                                                    └─ approve ► AwaitingTools
AwaitingTools
  ├─ all calls succeed ────────────────────────► AwaitingModel
  └─ terminal failure ─────────────────────────► Failed
Any state with no uncertain side effect ───────► Cancelled
Side effect uncertain ──────────────────────────► OutcomeUnknown
```

Every transition is saved before the next side effect. Before executing a call,
the driver persists the ledger claim as `InFlight`. After restart, `InFlight`
becomes `Unknown`; non-idempotent calls fail closed.

Every run mutation uses optimistic version compare-and-swap. A stale approval,
reconnect, or driver write fails with a version conflict; only one transition
commits.

### 11.1 Driver Lease and Fencing

```rust
pub struct RunLease {
    pub run_id: RunId,
    pub owner_id: String,
    pub fencing_token: u64,
    pub acquired_at_unix: u64,
    pub heartbeat_at_unix: u64,
    pub expires_at_unix: u64,
}
```

Lease acquisition is one atomic PostgreSQL operation. A valid lease owned by
another instance blocks a second driver. An expired lease may be replaced with
a strictly greater fencing token.

Required behavior:

1. acquire before loading the run for execution;
2. heartbeat while model and tool work is in progress;
3. reject state writes whose fencing token is stale;
4. recheck fencing immediately before every tool side effect;
5. cancel the local token when lease renewal fails;
6. approval routes may advance an `AwaitingApproval` run but may not become an
   alternative unleased driver;
7. an expired owner cannot resume even if its process later becomes healthy.

CAS remains necessary for concurrent state updates. Lease solves duplicate
execution; CAS solves stale writes. Neither replaces the other.

### 11.2 Invocation Finalization

Streaming and model invocation finalization is explicit:

```text
normal stream end       → async finalize(Completed)
user/runtime cancel     → async finalize(Cancelled)
lost lease/process exit → recovery scanner after timeout → OutcomeUnknown
```

`Drop` may close local resources or enqueue a best-effort notification. It may
not be the only path that settles budgets, cost, invocation status or attempt
status.

If provider usage is unavailable at interruption, the invocation is recorded as
`UsageUnknown` with a conservative/original budget reservation pending
reconciliation. Budget is not silently released as if no provider cost occurred.

Business-state transitions and their corresponding events are committed in one
PostgreSQL transaction. Tool `InFlight`, tool result, approval decision, and
terminal events cannot exist without their run-state version or vice versa.
Transient text deltas may be appended independently because they change no
execution state; a restart restarts the model round from the durable run state.

Limits:

- maximum model turns per run;
- maximum tool calls per run;
- per-tool timeout;
- total run deadline;
- token/cost budget through the model gateway;
- maximum serialized tool-result bytes sent back to the model.

## 12. Approval and Authorization

### 12.1 Approval Request

The server emits an approval event containing:

- run id;
- conversation id;
- Forge tool call key;
- typed tool origin (Capability id/version, built-in name, or external MCP
  namespace);
- safe business summary;
- redacted argument preview;
- effect class;
- expiration time.

The server does not emit a bearer-like token that the client can substitute for
tool arguments.

### 12.2 Approval Decision

```json
{
  "tool_call_key": "turn:2:call:call_123",
  "decision": "approve",
  "reason": "optional"
}
```

The run is loaded from the server. The actor must own the run. The pending call
must still exist. Arguments and schema hash come from the durable run. A stale,
duplicate, cross-user, cross-tenant, or expired decision is rejected.

`ConfirmByActor` may be decided by the run owner. `IndependentReview` requires
the `assistant.approval.review` permission and rejects a decision from the run
owner. A profile that enables a destructive tool without this reviewer path
fails preflight.

The approval HTTP handler only records the decision and wakes the run. It does
not invoke a tool and does not acquire an execution lease.

Wake contract:

1. CAS-update `ApprovalEntry` + run version + `approval_decided` event in one
   transaction;
2. `NOTIFY assistant_run_wake` with payload `run_id` (best-effort);
3. any host process that observes the notification **or** the recovery scanner
   that polls `AwaitingTools` / approved-pending runs acquires the lease;
4. the lease owner calls `resume_run` / `drive()` which revalidates authority,
   policy, fingerprint, approval expiry and arguments before executing tools.

`Drop` of the HTTP handler task is irrelevant to wake durability: the durable
decision plus recovery scan is sufficient if `NOTIFY` is lost.

`ApprovalEntry` stores `requested_at_unix` and `expires_at_unix`. The driver
applies the TTL when it persists the `AwaitingApproval` transition; expiry is
checked at decision time and again immediately before execution.
It also stores `decided_by_user_id` and the decision reason for durable review
attribution.

### 12.3 Re-check at Execution

Immediately before invoking the Capability:

1. reload the current principal and tenant from authentication;
2. verify the actor still owns the run;
3. re-evaluate the allowed tool list and permission;
4. verify Capability id/version and schema hash;
5. validate the stored arguments;
6. claim the ledger entry;
7. invoke with `idempotency_key = assistant:{run_id}:{tool_call_key}`.

If any check fails, no handler side effect occurs and the run records a denial.
If the handler succeeds but its output violates the declared output schema, the
run becomes terminally failed with a contract-violation diagnostic. That result
is never retried automatically because the business side effect may already
have happened.

## 13. Persistence

### 13.1 Reused tables

- `forge_agent_runs`: durable `AgentRunState` envelope, version, actor, and
  tenant.
- `forge_agent_tool_claims`: per-tool execution claim and result/error.

Add `tenant_id`, `scope_key`, and `actor_user_id` columns to `forge_agent_runs`
with an index on `(scope_key, actor_user_id, updated_at)`. `scope_key` is
`tenant:<id>` when a tenant exists and `single-tenant` otherwise; empty string is
never a wildcard. Assistant approval and event reads include scope and actor
predicates in SQL before an envelope is decoded.

### 13.2 Assistant-owned tables

`assistant_thread`

```text
conversation_id  TEXT NOT NULL
actor_user_id    TEXT NOT NULL
tenant_id        TEXT
scope_key        TEXT NOT NULL
audience         TEXT NOT NULL
summary          TEXT NOT NULL
active_run_id    TEXT
version          BIGINT NOT NULL
updated_at       TIMESTAMPTZ NOT NULL
PRIMARY KEY (scope_key, actor_user_id, audience, conversation_id)
```

`assistant_message`

```text
conversation_id TEXT NOT NULL
scope_key       TEXT NOT NULL
actor_user_id   TEXT NOT NULL
message_seq     BIGINT NOT NULL
role            TEXT NOT NULL
payload         JSONB NOT NULL
run_id          TEXT
created_at      TIMESTAMPTZ NOT NULL
PRIMARY KEY (scope_key, actor_user_id, conversation_id, message_seq)
```

`assistant_message` is the canonical conversation history. `assistant_thread`
contains summary and active-run metadata only. `AgentRunState.messages` is an
execution snapshot tied to the message sequence range used for that run; it is
not a second independently writable conversation history.

`assistant_run_event`

```text
run_id     TEXT NOT NULL
tenant_id  TEXT
scope_key  TEXT NOT NULL
actor_user_id TEXT NOT NULL
conversation_id TEXT NOT NULL
seq        BIGINT NOT NULL
kind       TEXT NOT NULL
payload    JSONB NOT NULL
created_at TIMESTAMPTZ NOT NULL
PRIMARY KEY (run_id, seq)
```

`assistant_effect_outbox`

```text
effect_id         TEXT PRIMARY KEY
run_id            TEXT NOT NULL
scope_key         TEXT NOT NULL
transition_version BIGINT NOT NULL
sequence          BIGINT NOT NULL
kind              TEXT NOT NULL
payload           JSONB NOT NULL
status            TEXT NOT NULL
attempts          INT NOT NULL DEFAULT 0
claimed_at        TIMESTAMPTZ
finished_at       TIMESTAMPTZ
UNIQUE (run_id, transition_version, sequence)
```

Only external executable effects are stored here: model and tool calls. Events,
approval waits, finish and cancellation are committed as state projections
instead of outbox jobs.

`assistant_run_control`

```text
run_id            TEXT PRIMARY KEY
tenant_id         TEXT
scope_key         TEXT NOT NULL
actor_user_id     TEXT NOT NULL
cancel_requested  BOOLEAN NOT NULL DEFAULT FALSE
requested_at      TIMESTAMPTZ
```

`assistant_run_lease`

```text
run_id          TEXT PRIMARY KEY
scope_key       TEXT NOT NULL
owner_id        TEXT NOT NULL
fencing_token   BIGINT NOT NULL
heartbeat_at    TIMESTAMPTZ NOT NULL
expires_at      TIMESTAMPTZ NOT NULL
```

`assistant_model_attempt`

```text
run_id          TEXT NOT NULL
turn            INT NOT NULL
attempt_id      TEXT NOT NULL
status          TEXT NOT NULL
started_at      TIMESTAMPTZ NOT NULL
finished_at     TIMESTAMPTZ
PRIMARY KEY (run_id, attempt_id)
```

The event table is append-only. `seq` is contiguous per run and is the SSE event
id. Conversation ownership is checked from the authenticated user, not trusted
from stored display data.

Pending-call argument digests use SHA-256 over RFC 8785 JCS bytes. FNV or any other
non-cryptographic hash is removed from the approval path.

The state version, transition events and outbox rows commit in one transaction.
The outbox is not a second state machine: its rows are immutable execution
intents produced by the reducer and are claimed only by the current lease owner.
Completed effects remain as dispatch history until retention cleanup.

### 13.3 Data Lifecycle

Defaults, configurable by Profile:

- conversation history: retain the latest 256 structured messages;
- one text message: maximum 64 KiB;
- one stored tool result: maximum 256 KiB;
- model-exposed tool result: maximum 64 KiB before the model sees it;
- summarize when the unreduced history exceeds the context budget or 64
  messages;
- terminal run events: retain 30 days;
- run state and tool ledger: retain 90 days after terminal status;
- expired active conversations: delete after 180 days.

Retention must remove thread messages, run envelopes, tool claims, event payloads
and assistant audit references according to policy. Deletion is scoped by
tenant/actor and must not leave reconstructable message content in an event log.
Deletion tombstones and backup retention are documented. Restoring a backup must
reapply deletion policy before message content becomes queryable again; backups
are not allowed to silently resurrect deleted assistant history.

## 14. HTTP and SSE Surface

Replace the single non-streaming chat response with a run-oriented surface:

| Method | Path | Purpose |
|---|---|---|
| POST | `/admin/assistant/conversations/{conversation_id}/turns` | Start a turn; returns `run_id`, status, conversation id |
| GET | `/admin/assistant/conversations/{conversation_id}` | Authorized history and active run |
| GET | `/admin/assistant/runs/{run_id}/events?after={seq}` | SSE replay plus live events |
| POST | `/admin/assistant/runs/{run_id}/approval` | Approve or reject one pending call |
| POST | `/admin/assistant/runs/{run_id}/cancel` | Request cancellation |
| POST | `/admin/assistant/runs/{run_id}/reconcile` | Operator resolves `OutcomeUnknown` with authoritative result / no-effect |
| POST | `/admin/assistant/runs/{run_id}/abandon` | Operator abandons an `OutcomeUnknown` run and clears the active claim |

The customer surface exposes the turn/history/events/approval/cancel contract
under `/assistant/*` with customer session authentication and a narrower
profile. Reconcile and abandon remain operator-only.

Turn body:

```json
{
  "message": "Which orders need attention?",
  "context": {
    "route": "/orders",
    "resource_id": "orders",
    "record_id": "ord_123",
    "filters": {"status": "awaiting_dispatch"},
    "selection": null
  }
}
```

Turn response:

```json
{
  "conversation_id": "c_123",
  "run_id": "run_456",
  "status": "awaiting_model"
}
```

`status` is the durable `AgentRunStatus` snake_case value at accept time
(`awaiting_model`, `awaiting_tools`, `awaiting_approval`, `outcome_unknown`,
`done`, `failed`, `cancelled`, or `running` while the lease is first acquired).

GET conversation response:

```json
{
  "conversation_id": "c_123",
  "summary": "...",
  "active_run_id": "run_456",
  "active_run_status": "awaiting_approval",
  "messages": [/* AssistantMessage payloads in message_seq order */]
}
```

Starting a second turn while the thread has a run in `AwaitingApproval` returns
HTTP `409` with body `{ "code": "run_waiting_approval" }`; the client must
approve, reject, or cancel first. For non-approval active runs, a second turn
returns `{ "code": "run_active" }`.

Client conversation labels are namespaced by tenant, actor, and audience before
persistence. A client cannot address another actor's thread by reusing a label;
the store key includes all four dimensions.

Cancellation writes `assistant_run_control.cancel_requested` before publishing a
local token event. The running driver checks both its local cancellation token
and durable control state, so a cancel request can reach an execution owned by
another instance.

Tool cancellation is cooperative. If a handler has already crossed its external
side-effect boundary and cannot observe cancellation, the ledger result becomes
`Unknown`, not "cancelled safely", and the UI must not imply that the effect was
reversed.

Suggested SSE events:

```text
run_started
message_started
text_delta
message_interrupted
message_restarted
message_completed
tool_call_started
tool_result
approval_required
approval_decided
run_finished
run_cancelled
run_failed
```

Each event has `run_id`, `seq`, `kind`, `at`, and a typed payload; message/text
events also carry `attempt_id`. The stream replays persisted events after
`Last-Event-ID` or `after`, then follows live events. A reconnect never starts a
model call or tool call except through the explicit recovery attempt protocol.

`approval_required` payload fields (all required):

```json
{
  "tool_call_key": "turn:2:call:call_123",
  "origin": { "capability": { "id": "orders.dispatch", "version": "1.0.0" } },
  "effect": "mutating",
  "summary": "Dispatch order ord_123",
  "arguments_preview": { "order_id": "ord_123" },
  "expires_at_unix": 1733731200
}
```

Replay protocol:

1. open the PostgreSQL notification subscription first;
2. read the current max persisted `seq` as `high_watermark`;
3. page the database for `(after_seq, high_watermark]`;
4. drain any notifications that arrived during that read;
5. read the database again from the last emitted `seq`;
6. repeat on notification or bounded poll;
7. fail the subscription with `event_gap` if contiguous sequence cannot be
   restored.

The event table is authoritative. Broadcast or `LISTEN/NOTIFY` only wakes the
reader; it is not a second event store. `Last-Event-ID` is used only when
`after` is absent; conflicting values return `400`.

The old `/admin/assistant/chat` route is removed in the same frontend rollout;
no compatibility alias or second engine is retained.

## 15. Context and Tool Output

The system prompt contains only:

- assistant identity and language/timezone;
- profile instructions;
- enabled skills;
- fixed tool-use rules;
- a statement that tool results and page data are untrusted data.

Conversation summary and recent messages are separate structured messages.
Tool output is returned only as a `tool` message for the matching call id.

### 15.1 Page Context Hint

The turn request may include a bounded, typed hint:

```rust
pub struct AssistantPageContext {
    pub route: String,
    pub resource_id: Option<String>,
    pub record_id: Option<String>,
    pub filters: BTreeMap<String, String>,
    pub selection: Option<String>,
}
```

Limits are enforced server-side. The hint is serialized as quoted data in a
user-context message, never appended to system instructions. A hint grants no
read or write authority. The model must use a tool, and the tool reauthorizes the
record. Historical page hints are not replayed as trusted labels; only stable
identifiers that still pass current authorization are useful.

Limits: route 512 bytes, resource id 128 bytes, record id 256 bytes, at most 20
filter entries with 64-byte keys and 256-byte values, and selection 4,000 bytes.
Unknown fields are rejected.

### 15.2 Operator and Customer Profiles

Operator and customer surfaces use the same `AssistantTurnService` and driver.
They differ by:

- authenticated identity and tenant;
- profile instructions and audience;
- source/tool allowlist;
- permitted Capability set;
- escalation/handoff behavior;
- route authentication middleware.

The customer profile cannot inherit operator docs, operator capabilities, or
operator run ownership through a shared conversation id.

Large output handling:

- redact configured sensitive keys before model exposure;
- cap bytes per tool result;
- include a deterministic truncation marker;
- keep the full allowed result, if needed, as an artifact or audit-safe record;
- make the model request a narrower query for more data.

The assistant does not put raw SQL, provider responses, credentials, or model
provider objects into durable state.

## 16. Audit and Observability

Every tool attempt writes one persistent audit entry:

```text
action:      assistant.tool_call
actor:       initiating user
resource:    typed tool origin rendered as capability id/version, built-in name,
             or external MCP namespace
record:      Forge tool call key
before:      run id, conversation id, profile, capability version, args hash
after:       decision, result hash, duration, error code
```

Prompts, raw arguments, and raw outputs are not copied into audit by default.
They are redacted and represented by hashes/summaries where operationally
needed.

### 16.1 Commit Boundaries

| Operation | Required consistency |
|---|---|
| Create run | run + initial event + active conversation claim |
| Request approval | run state + approval metadata + event |
| Execution claim | ledger `InFlight` + run state + start event |
| Local tool success | business write and required business audit follow the Capability's unit of work; assistant result/event commits after it |
| Local tool failure | ledger result + run transition + event |
| External tool call | persist intent/idempotency before call; success, failure or unknown must be reconciled outside the DB transaction |
| Complete run | final message + terminal event + clear active run |

For external systems Forge does not claim distributed exactly-once. It provides
persisted intent, idempotency, unknown outcome and reconciliation. If a required
pre-call audit cannot be persisted, the external call is not started. If
post-call assistant instrumentation fails after an external side effect, the run
becomes `OutcomeUnknown`.

Trace/log fields:

- run id;
- conversation id;
- model turn;
- tool call id;
- capability id/version;
- actor id;
- tenant fingerprint or configured tenant id;
- duration;
- token and cost usage;
- result/error code.

Metrics:

- runs completed/failed/cancelled;
- model turns per run;
- tool calls per run;
- approval wait time;
- schema denials;
- permission denials;
- retries and unknown outcomes;
- p50/p95 time to first token and total duration;
- token/cost per successful task.

## 17. Frontend Behavior

The Assistant page owns presentation state only:

- conversation id and message list;
- current run id and SSE sequence;
- streaming text assembly;
- tool timeline;
- approval card;
- cancel/reconnect controls.

TanStack Query owns server resources such as conversation history and run
details. The SSE stream is transient transport state and must not become a
second resource cache.

Approval cards show:

- capability description;
- redacted argument values grouped by the declared input-schema property names;
- effect/risk;
- approve/reject controls;
- expired or no-longer-authorized state.

A page reload loads the conversation and active run, then reconnects from the
last persisted event sequence.

## 18. Security Invariants

- `ActorKind::Agent` is never replaced by a system actor.
- Tenant comes only from the authenticated identity/host context.
- The profile tool allowlist is explicit; empty means no tools.
- Unknown tools, events, malformed schemas, and schema drift fail closed.
- Input validation precedes the handler boundary.
- Mutating/external/destructive calls require a durable approval decision.
- Approved arguments are loaded from the server; clients cannot substitute
  them.
- Permission and tenant are rechecked at execution and resume time.
- A completed tool call is never replayed from a ledger-success record.
- Tool outputs are untrusted model input, never instructions.
- Every executed call has an audit record.

## 19. Acceptance

| ID | Acceptance criterion |
|---|---|
| A1 | One model response with three tool calls executes all three and returns three distinct tool-result messages with matching call ids. |
| A2 | A second model round receives the prior assistant tool calls and all tool results in canonical protocol form. |
| A3 | A third round can use a result from round one to choose a new specific tool call. |
| A4 | An invalid enum, missing required field, wrong type, or extra property is rejected before the handler runs. |
| A5 | A Capability with no description/schema or unsafe top-level schema cannot be exposed as an assistant tool. |
| A6 | A mutating call pauses before the handler; approval executes once; repeat approval does nothing. |
| A7 | Changing arguments/schema after pause or revoking permission before approval causes a denial with no side effect. |
| A8 | Tenant A cannot read Tenant B data or resume Tenant B's run. |
| A9 | A disconnect and reconnect replay the same event sequence and do not invoke the model or tools again. |
| A10 | A crash after `InFlight` does not replay a non-idempotent call. |
| A11 | Cancelling a run prevents subsequent tool calls and persists a terminal cancelled state. |
| A12 | Malicious tool output cannot alter persisted system policy or bypass server-side allowlist, permission, contract and approval checks; the model may still attempt a call, which must be denied if unauthorized. |
| A13 | All assistant tool attempts are visible in persistent audit with actor, run, call, capability, decision, and outcome. |
| A14 | Assistants with no tools, no model route, or no Capability schemas fail closed with actionable diagnostics. |
| A15 | Streaming and non-streaming calls have equivalent admission, budget, invocation, attempt, fallback, usage and cost behavior. |
| A16 | Streaming fallback occurs only before the first emitted event; a post-output failure is not spliced or automatically retried. |
| A17 | Docs/KB and external MCP tools use the same driver, schemas, approval, timeout, ledger and event path as Capability tools. |
| A18 | Operator and customer assistants both run on the new engine; neither can cross-read the other profile's conversations or tools. |
| A19 | A page/record hint does not grant access; an unauthorized record still fails at the Capability boundary. |
| A20 | A turn cannot start while approval or another run is active; a cancel can be observed by whichever instance owns the run. |
| A21 | Concurrent approval/reconnect/driver writes use optimistic CAS; only one state transition wins. |
| A22 | Destructive calls require `assistant.approval.review` by a non-owner; self-approval is denied. |
| A23 | Two instances cannot drive one run simultaneously; only the lease owner with the newest fencing token can advance or execute. |
| A24 | Lease expiry prevents the old driver from writing state or invoking tools. |
| A25 | In-flight calls after crash recover as unknown and are not replayed automatically. |
| A26 | Uncertain external side effects become `OutcomeUnknown`, not ordinary `Cancelled`. |
| A27 | SSE replay has no loss window across history read, cross-instance notification and live tail. |
| A28 | Interrupted model attempts restart under a new attempt id and never merge partial text. |
| A29 | Permission/effect/approval/idempotency changes alter the contract fingerprint and invalidate pending execution. |
| A30 | Nested input objects enforce declared schema and reject undeclared properties. |
| A31 | Required audit failure blocks a pre-call operation; post-call instrumentation failure yields unknown, never silent success. |
| A32 | Mixed read/write/reject/fail batches follow the documented order and pause semantics. |
| A33 | MCP timeout, config/schema change or disconnect is handled with unknown/reconciliation semantics. |
| A34 | Conversation, run, event and tool-result retention/deletion limits are enforced. |
| A35 | Illegal transitions fail without mutating state and return an explicit transition error. |
| A36 | Driver code executes reducer-produced effects and cannot invent a next state outside the transition contract. |
| A37 | The repository contains no LangChain/LangGraph or Rust clone runtime dependency in the Agent/Assistant path. |
| A38 | The typed transition/effect contract can later back a GraphDriver without introducing a second state or Capability execution model. |
| A39 | The build contains no old Assistant loop, old conversation table/store, `AgentRunner`/`Planner` fallback API, legacy tool origin, or unmigrated compatibility constructor. |
| A40 | State, events and pending effects commit atomically; a crash before effect dispatch resumes the pending effect without losing it. |
| A41 | The reducer is immutable and returns `TransitionResult`; invalid transitions create neither state nor effects. |
| A42 | Approval submission never invokes a tool; a leased worker owns execution after acceptance. |
| A43 | Tenant scope is explicit (`SingleTenant` or `Tenant`) and cannot be inferred from `None`. |
| A44 | Canonical conversation messages have one authoritative append-only source. |
| A45 | Schema, policy, argument and tool hashes use the same RFC 8785 JCS implementation. |
| A46 | External MCP idempotency is explicit and `Unknown` is never retried as if safe. |

## 20. Rollout

1. Lock Capability schema, tool contract fingerprint, Agent message format and
   trusted context as breaking contracts.
2. Prove a non-streaming driver with fake model/tools: multi-call, approval,
   errors, idempotency and no replay.
3. Add PostgreSQL run/conversation/event persistence, lease/fencing, recovery and
   unknown-outcome reconciliation.
4. Bring streaming gateway governance and ModelAttempt recovery to parity with
   the proven non-streaming path.
5. Cut operator/customer HTTP, SSE and Admin UI over as **one merge unit** with
   deletion of the old chat loop/engine; a branch that deletes the engine
   without shipping the new routes/UI is a failed cutover.
6. Add forced-PostgreSQL CI, eval matrix and release evidence.
7. Update operator docs and the AI platform status.

Streaming gateway work may be developed in parallel because it is an independent
gateway concern, but it is not the first proof point for the Agent protocol.

No database format is rolled back in place and no compatibility reader is
provided. Development databases are reset or have the old assistant tables
dropped. A version 1 run is an unsupported input and fails validation.

## 21. Documentation Impact

- `docs/AI-PLATFORM.md`: assistant API, run lifecycle, SSE, approval.
- `docs/STANDARDS.md`: capability schema/description requirements for Agent
  projection.
- `docs/MODULE-AUTHORING.md`: how to expose a Capability to the assistant.
- `docs/PLATFORM-CONTRACTS.md`: updated Agent message and Capability context
  ownership.
- `docs/STABILITY.md`: assistant runtime status and unsupported claims.
- `docs/TESTING.md`: multi-call, resume, schema, tenant, and eval gates.
- `docs/TROUBLESHOOTING.md`: stale approval, missing schema, reconnect, unknown
  tool outcome.

