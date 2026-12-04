# AI Authoring and Conformance Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Give AI and human authors deterministic diagnostics, conformance, and
acceptance scenarios without introducing a business-code generator — then expose
the same typed Admin contract as read-only MCP tools and an approval-gated
assistant.

**Architecture:** `forge inspect --json` and the Module conformance kit consume
the exact graph/catalog used by startup. Authoring guidance describes decisions,
not templates. Acceptance runs an AI agent against clean fixtures for CRUD and
non-CRUD scenarios. The MCP projection reuses the **capability catalog**,
`AdminPolicy`, and `AuditSink`; Admin resources are synthesized into query
capabilities, so there is no second tool schema.

**Tech Stack:** Rust 1.85+, forge-cli, forge-conformance, serde_json, `rmcp`
(MCP SDK, feature-gated), forge-agent/rig, Vitest only where Admin projection is
exercised.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

**Status:** 0.2/0.3 track. Tasks 1–5 (authoring/conformance) are unchanged. Tasks
6–7 (read-only MCP) ship in 0.2 alongside the module ecosystem; Tasks 8–9 (HTTP
transport + assistant) move to 0.3 so module contracts stabilize first. Every
call authorized and audited; no runtime LLM-generated SQL or policy. Do not start
before the 0.1.x release gate passes.

## Global Constraints

- Inspect output is versioned and deterministic.
- Conformance consumes compiled descriptors, not source-text scans.
- No `forge generate <resource>` command.
- CI validates deterministic fixtures; a live AI authoring run is periodic
  evidence, not a flaky required CI job.
- CRUD is one scenario, not the dominant path.
- MCP tools are read-only in 0.2; write tools require an approval flow and are
  out of scope here.
- Every tool invocation runs `AdminPolicy` and writes an audit row; no bypass.
- No LLM-generated SQL, endpoints, or authorization decisions.
- The Admin schema stays the only tool-schema source; a hand-written tool list
  fails review.
- MCP and assistant dependencies are feature-gated and absent from the 0.1.x
  binary.

## Review Focus

- Inspect output must match startup validation exactly.
- Sorting must be stable across HashMap iteration order.
- AI-generated source must remain editable after the acceptance run.
- Duplicate descriptors and unknown fields must fail closed.
- Non-CRUD reference must not expose Admin metadata accidentally.
- An actor without `resource.read` cannot read records through MCP.
- A resource added in Rust appears as an MCP tool after restart, with no edits.
- Tool input outside declared filters/operators is rejected, not coerced.
- An assistant write attempt without approval never reaches the database.

---

### Task 1: Add Module Conformance Kit

**Files:**
- Create: `crates/testing/forge-conformance/src/module.rs`
- Modify: `crates/testing/forge-conformance/src/lib.rs`
- Create: `crates/testing/forge-conformance/tests/module.rs`
- Modify: `docs/STANDARDS.md`

**Interfaces:**

```rust
pub struct ModuleConformanceInput {
    pub modules: Vec<Arc<dyn Module>>,
    pub profiles: Vec<ResolvedProfile>,
    pub expected_capabilities: Vec<String>,
}

pub fn assert_module_conformance(input: ModuleConformanceInput);
```

- [ ] **Step 1: Write failing tests**

Use a valid non-CRUD Module, an undeclared contribution, a Seam cycle, and a
shutdown leak.

- [ ] **Step 2: Verify RED**

Run: `cargo test -p forge-conformance --test module`
Expected: FAIL.

- [ ] **Step 3: Implement conformance**

Reuse Kernel/Compose validation. Do not add an independent descriptor parser.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-conformance`
Expected: PASS.

### Task 2: Add Versioned Inspect JSON

**Files:**
- Create: `crates/tools/forge-cli/src/commands/inspect.rs`
- Modify: `crates/tools/forge-cli/src/commands/mod.rs`
- Modify: `crates/tools/forge-cli/src/main.rs`
- Create: `crates/tools/forge-cli/tests/fixtures/inspect/*.json`
- Modify: `crates/tools/forge-cli/tests/cli.rs`

**Interfaces:**

```json
{
  "inspect_schema_version": 1,
  "profile": {},
  "modules": [],
  "seams": [],
  "capabilities": [],
  "projections": [],
  "diagnostics": []
}
```

- [ ] **Step 1: Write failing golden tests**

Assert exact field names, sorted arrays, stable exit codes, and diagnostics for a
missing capability/Seam. Assert `INSPECT_SCHEMA_VERSION_UNSUPPORTED` for an
unknown inspect major.

- [ ] **Step 2: Verify RED**

Run: `cargo test -p forge-cli --test cli inspect`
Expected: FAIL.

- [ ] **Step 3: Implement inspect from startup graph/catalog**

Do not read hand-written catalog files.

- [ ] **Step 4: Add unknown inspect-major rejection**

Consumers must fail rather than guess when the schema major is unsupported.

- [ ] **Step 5: Verify**

Run:

```text
cargo test -p forge-cli --test cli
cargo run -p forge-cli -- inspect --json
```

Expected: PASS and valid JSON.

### Task 3: Add the AI Authoring Decision Guide

**Files:**
- Create: `docs/AUTHORING.md`
- Modify: `AGENTS.md`
- Modify: `docs/STANDARDS.md`
- Modify: `.cursor/rules/forge-standards.mdc`

**Interfaces:**
- Decision guide covers:
  - simple CRUD;
  - custom command;
  - approval workflow;
  - background job;
  - event consumer;
  - storage/provider adapter;
  - Agent Tool projection.
- It must explicitly reject fixed business templates/code generators.

- [ ] **Step 1: Write authoring scenarios**

For each shape, specify required contracts, tests, migrations, policy, and
projection.

- [ ] **Step 2: Add an anti-goal checklist**

Reject hidden host branches, descriptor-only capabilities, manual catalog maps,
and generated files as the authority.

- [ ] **Step 3: Verify links and examples**

Run the standards gate and check all referenced paths exist.

### Task 4: Create AI Authoring Evidence Harness

**Files:**
- Create: `scripts/ai-authoring/README.md`
- Create: `scripts/ai-authoring/scenarios/*.md`
- Create: `scripts/ai-authoring/check-scenario.ps1`
- Create: `scripts/ai-authoring/fixtures/clean-app/**`

**Interfaces:**
- Four scenarios:
  1. add basic dictionary CRUD;
  2. add no-CRUD refund approval;
  3. add event consumer with idempotency;
  4. remove an optional Module.
- Each scenario declares allowed host edits, required files, rejected patterns,
  and gate commands.
- CI runs structural fixture-negative checks and inspect/conformance only.
- A live AI run is recorded as an optional evidence package with prompt, diff,
  failures, and final gates.

- [ ] **Step 1: Add a negative harness test**

Provide a deliberately incomplete scenario and confirm the checker fails.

- [ ] **Step 2: Verify RED**

Run: `powershell -File scripts/ai-authoring/check-scenario.ps1 -Scenario incomplete`
Expected: FAIL.

- [ ] **Step 3: Implement checker**

The checker runs compile/tests/inspect and checks structural outcomes. It must
not grep for a preferred implementation body.

- [ ] **Step 4: Run one scenario manually with an AI agent**

Record the prompt, changed-file list, failed attempts, gate results, and final
review comments. This is periodic evidence and is not connected to required CI.

- [ ] **Step 5: Verify**

Run all fixture-negative tests.
Expected: PASS.

### Task 5: Authoring Feedback Quality Gate

**Files:**
- Modify: `crates/tools/forge-cli/src/commands/check.rs`
- Modify: `crates/tools/forge-cli/src/commands/doctor.rs`
- Create: `crates/tools/forge-cli/tests/diagnostics.rs`

**Interfaces:**
- Diagnostics provide stable codes for missing capability, ownership conflict,
  bad descriptor, missing Seam, feature omission, and projection mismatch.

- [ ] **Step 1: Write failing diagnostic tests**

Assert code, owner, path, and actionable hint for each case.

- [ ] **Step 2: Verify RED**

Run: `cargo test -p forge-cli --test diagnostics`
Expected: FAIL.

- [ ] **Step 3: Implement stable diagnostic envelopes**

Keep human text separate from machine code.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-cli`
Expected: PASS.

### Checkpoint: after Tasks 1–5

- [ ] Conformance, inspect, diagnostics, and authoring harness suites pass
- [ ] `forge inspect --json` output is stable across runs
- [ ] Human review before the MCP projection work

### Task 6: Capability Tool Projection (Read-Only)

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/tools.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/meta.rs` (synthesize CRUD query capabilities)
- Test: `crates/runtime/forge-admin-runtime/tests/tools.rs`

**Interfaces:**
- Consumes: `CapabilityCatalog` (Plan 1) and `AdminResourceSpec` only to
  synthesize `admin.resource.<id>.query` / `.get` query capabilities.
- Produces:

```rust
pub struct McpToolSpec {
    pub name: String,              // capability id, verbatim
    pub description: String,
    pub input_schema: serde_json::Value, // descriptor input SchemaRef
    pub capability_id: String,
    pub read_only: bool,
}

pub fn mcp_tools(catalog: &CapabilityCatalog) -> Vec<McpToolSpec>;
```

- Only `CapabilityKind::Query` + `EffectClass::ReadOnly` + non-`External`
  capabilities become tools; mutating/destructive capabilities are excluded in 0.2.
- Meta tools (`admin.list_resources`, `admin.describe_resource`) are the only
  hand-written tools and expose catalog metadata, not data.
- There is no parallel tool schema: a capability without an input schema is not
  exposed as a tool.

- [ ] **Step 1: Write the failing projection test**

```rust
let tools = mcp_tools(&catalog_with(
    query("distribution.plan_for"),
    query("admin.resource.orders.query"),
    command("mall.order.create"),
));
assert_eq!(tools.len(), 2);                      // command excluded
assert_eq!(tools[0].name, "distribution.plan_for");
assert_eq!(tools[0].input_schema, descriptor_input("distribution.plan_for"));
```

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-runtime --test tools`
Expected: FAIL.

- [ ] **Step 3: Implement projection from the catalog**

No per-resource tool list. CRUD query capabilities are synthesized from
`AdminResourceSpec` at registration and then flow through the same catalog.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-admin-runtime --test tools`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime
git commit -m "feat: project capabilities as read-only MCP tools"
```

### Task 7: MCP Stdio Server With Policy and Audit

**Files:**
- Create: `crates/tools/forge-mcp/Cargo.toml`
- Create: `crates/tools/forge-mcp/src/main.rs`
- Modify: `Cargo.toml`, `scripts/check-dep-edges.ps1`, `scripts/check-dep-edges.sh`
- Test: `crates/tools/forge-mcp/tests/stdio.rs`

**Interfaces:**
- CLI: `forge-mcp --actor <user-id>` (reads `FORGE_DATABASE_URL`).
- Protocol: MCP `initialize`, `tools/list`, `tools/call` over stdio via `rmcp`.
- Every call: resolve actor → `AdminPolicy` check → query → `AuditSink` row
  `mcp.tool_call` with actor, tool, resource, decision.

- [ ] **Step 1: Write the failing stdio test**

Start the binary with a fixture DB; assert `tools/list` contains
`admin.query_records`; call it as an actor lacking `orders.read` and assert a
JSON-RPC error plus one audit row.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-mcp --test stdio`
Expected: FAIL (binary missing).

- [ ] **Step 3: Implement the stdio server**

Reuse `admin_tools`, `AdminRuntime`, and `AuditSink`; do not re-implement SQL or
authorization. Pin the `rmcp` version in `Cargo.toml`.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-mcp && cargo run -p forge-mcp -- --help`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/tools/forge-mcp Cargo.toml scripts
git commit -m "feat: add read-only MCP stdio server"
```

### Checkpoint: after Tasks 6–7

- [ ] Tools are derived from `AdminResourceSpec` only
- [ ] Unauthorized tool calls fail closed and leave audit rows
- [ ] Human review before exposing HTTP transport

### Task 8: HTTP MCP Endpoint (0.3, Feature `mcp-http`)

**Files:**
- Create: `apps/forge-admin/server/src/http/mcp.rs`
- Modify: `apps/forge-admin/server/src/http/mod.rs`, `src/config.rs`,
  `src/wiring/modules.rs`, `apps/forge-admin/server/Cargo.toml`
- Test: `apps/forge-admin/server/tests/mcp_http.rs`

**Interfaces:**
- Route: `POST /mcp` (streamable HTTP transport), session-cookie auth,
  same-origin check, per-session rate limit.
- Errors use the shared envelope: `401 unauthenticated`, `403 forbidden`,
  `429 rate_limited`.
- Audit rows include actor, tool, resource, decision, IP and user agent.

- [ ] **Step 1: Write the failing HTTP test**

Log in, `POST /mcp` `tools/list`, assert 200 and the same tool set as stdio;
without a session assert 401; with a read-blocked actor assert a JSON-RPC error
and no data leak.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test mcp_http`
Expected: FAIL (404).

- [ ] **Step 3: Implement the endpoint behind the feature**

Feature `mcp-http` is off by default; the route is not registered when the
feature is absent. Reuse the stdio tool registry and policy path.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-admin-server --features mcp-http --test mcp_http`
Expected: PASS.

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/server
git commit -m "feat: expose read-only MCP over HTTP"
```

### Task 9: Assistant With Approval Gate (0.3, Feature `assistant`)

**Files:**
- Create: `apps/forge-admin/server/src/http/assistant.rs`
- Modify: `apps/forge-admin/server/src/http/mod.rs`, `src/config.rs`,
  `apps/forge-admin/server/Cargo.toml`
- Create: `scripts/ai-eval/README.md`, `scripts/ai-eval/transcripts/*.json`
- Test: `apps/forge-admin/server/tests/assistant.rs`

**Interfaces:**
- Route: `POST /admin/assistant/chat` `{messages, approval_id?}`.
- Read tools execute inline. Write intents return
  `{status: "pending_approval", approval_id, proposal}` and never touch the DB.
- Executing requires the approval id plus the underlying write permission;
  execution is idempotent per approval id.
- Model configuration is `FORGE_AI_PROVIDER` / `FORGE_AI_MODEL`, feature-gated;
  no key means the route is disabled.

- [ ] **Step 1: Write the failing approval test**

Ask the assistant to delete a record; assert `pending_approval` and an unchanged
row count; approve with a token and assert exactly one deletion and one audit
row; approving twice is a no-op.

- [ ] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --features assistant --test assistant`
Expected: FAIL (route missing).

- [ ] **Step 3: Implement chat with tool calls and approval**

Use `forge-agent` + rig; tools come from Task 6; write proposals carry a
server-generated approval id bound to the actor and a TTL.

- [ ] **Step 4: Add replayable eval transcripts**

Record three transcripts (read query, refused write without permission,
approved write) and assert tool-call sequences, not model prose.

- [ ] **Step 5: Verify**

Run: `cargo test -p forge-admin-server --features assistant --test assistant`
Expected: PASS.

- [ ] **Step 6: Commit**

```bash
git add apps/forge-admin/server scripts/ai-eval
git commit -m "feat: add approval-gated admin assistant"
```

### Final Checkpoint (0.3)

- [ ] `cargo test --workspace --features mcp-http,assistant` passes
- [ ] Feature-off builds contain no MCP/assistant routes or dependencies
- [ ] Assistant transcripts replay deterministically in CI
- [ ] Docs list MCP tools, auth model, and the approval flow
