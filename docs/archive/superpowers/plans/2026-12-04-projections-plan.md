> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Projections Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans`. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Admin and Agent surfaces projections of the same contribution-bound
capability contracts, without a second business authority.

**Architecture:** Admin remains an optional Runtime projection. Agent Tool is a
`ProjectionKind` referencing a Command/Query capability and reuses the existing
approval, ledger, guardrail, and trace primitives. Both adapters consume the
Plan 1 `CapabilityCatalog`; neither re-declares schemas or policy.

**Tech Stack:** Forge Admin Runtime, Agent Runtime, Axum, serde/semver.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

**Depends on:** Plan 1 (`CapabilityDescriptor` / `CapabilityBinding` / catalog)
and Plan 2 Task 2 (`ModuleContext`, `ActorKind`).

**Ownership (2026-12-04 review):** This plan **owns** Capability→Admin and
Capability→Agent/MCP tool adapters (tool name = capability id). Plan 3B owns MCP
**transport** (stdio/HTTP) and the assistant `ToolSource` composition; 0.2 MCP
meta tools from `AdminResourceSpec` stay in Plan 3B Tasks 6–7 and do not live
here. Do not invent a second Agent Tool ontology in 3B.

## Global Constraints

- Projections cannot create a second business authority.
- Existing `AdminResourceContribution` behavior remains compatible.
- Non-CRUD capabilities compose without Admin metadata.
- Tool is a `ProjectionKind`, not a `CapabilityKind`.
- Runtime authorization remains deterministic and is re-checked once inside the
  shared capability implementation.
- Capability-id tools are additive to the four frozen 0.2 admin meta tools.
- A projection never copies policy or SQL; it references the capability binding.

## Review Focus

- A command can run without Admin.
- A capability may have both Admin and Agent projections without duplicated
  policy.
- Agent denial occurs before handler side effects.
- Existing CRM/Orders CRUD behavior does not regress.
- An unknown capability id or unsupported projection kind fails with the frozen
  projection code.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Projected Admin resources drift from capability schemas | High | Both are generated from `CapabilityDescriptor` in one function; golden fixtures |
| A second policy check appears in the projection | High | Projection calls the binding; the handler is the only policy point |
| Legacy CRUD breaks during adapter work | High | Compatibility tests run CRM/Orders before and after |
| Agent tool grants permissions not on the capability | High | Tool descriptor copies effect/approval/idempotency; unknown fields fail closed |
| Capability schemas are too weak for Admin filters | Med | Only `Query` capabilities with declared filters are projected; others stay tool-only |

## Open Questions

- Do Admin projections replace `AdminResourceContribution`? Decided: no; additive
  compatibility projection, legacy contributions stay.
- Are Agent tool names the capability ids? Decided: yes; MCP meta tools keep their
  four frozen names.

---

### Task 1: Add Admin Projection Adapter

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/projection.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/contribution.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/meta.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/admin.rs`
- Test: `crates/runtime/forge-admin-runtime/tests/projection.rs`

**Interfaces:**

```rust
pub struct AdminProjection {
    pub capability_id: String,
    pub version: semver::Version,
    pub resource_id: String,
    pub labels: LocalizedText,
    pub views: Vec<ViewSpec>,
    pub actions: Vec<ActionSpec>,
}

pub struct AdminProjectionContribution {
    pub projections: Vec<AdminProjection>,
}

/// Builds compatibility `AdminResourceSpec`s from capability contracts.
/// Existing `AdminResourceContribution`s win on `resource_id` collisions.
pub fn project_admin(
    catalog: &forge_compose::CapabilityCatalog,
    existing: &[AdminResourceSpec],
) -> Result<Vec<AdminResourceSpec>, ProjectionError>;
```

- `AdminProjection` references a contribution-bound operation and adds views or
  actions. It does not carry a schema: the schema comes from
  `CapabilityDescriptor.input/output`.
- `AdminResourceContribution` remains a supported compatibility projection.
- A command/query may have zero Admin projections.
- Colliding `resource_id` keeps the legacy contribution and records a
  `ProjectionError::Conflict` diagnostic; it never silently overwrites.

- [x] **Step 1: Write failing tests**

Test projected command visibility, no-Admin non-CRUD composition, legacy
`AdminResourceContribution` CRUD unchanged, and an override winning over a
projected view.

- [x] **Step 2: Verify RED**

Run: `cargo test -p forge-admin-runtime --test projection`
Expected: FAIL.

- [x] **Step 3: Implement the compatibility adapter**

Do not rewrite CRM/Orders as part of this task. Reuse `AdminResourceSpec` and
`ActionSpec`; the projected action invokes the capability binding, not a second
handler.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-admin-runtime -p forge-module-orders -p forge-module-crm`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime apps/forge-admin/server
git commit -m "feat: project capabilities as Admin resources"
```


### Task 2: Add Agent Tool Projection

**Files:**
- Create: `crates/runtime/forge-agent/src/capability_tool.rs`
- Modify: `crates/runtime/forge-agent/src/tool.rs`
- Modify: `crates/runtime/forge-agent/src/run_context.rs`
- Modify: `crates/runtime/forge-agent/src/lib.rs`
- Modify: `crates/contracts/forge-contracts/src/agent/mod.rs`
- Test: `crates/runtime/forge-agent/tests/capability_tools.rs`

**Interfaces:**

```rust
pub enum ApprovalRequirement { None, Confirm, Approval }

pub struct CapabilityTool {
    pub capability_id: String,
    pub version: semver::Version,
    pub definition: ToolDefinition,
    pub effect: EffectClass,
    pub approval: ApprovalRequirement,
    pub idempotency: IdempotencyClass,
}

pub enum ProjectionError {
    CapabilityMissing(String),   // PROJECTION_CAPABILITY_MISSING
    KindUnsupported(String),     // PROJECTION_KIND_UNSUPPORTED
    ApprovalRequired(String),
    IdempotencyRequired(String),
    PolicyUnknown(String),
}

pub fn capability_tools(
    catalog: &forge_compose::CapabilityCatalog,
) -> Result<Vec<CapabilityTool>, ProjectionError>;

pub async fn invoke_capability_tool(
    tool: &CapabilityTool,
    ctx: CapabilityInvokeContext,
    args: serde_json::Value,
) -> Result<serde_json::Value, ProjectionError>;
```

- `ToolDefinition` comes from `forge-agent`; do not add a parallel `ToolSpec`.
- Reject unknown capability ids, mutating tools without approval, destructive
  tools without `IdempotencyClass::Required`, and denied permissions **before**
  the handler runs.
- Reuse existing approval, guardrail, ledger, cancellation, and trace primitives.

- [x] **Step 1: Write failing tests**

Reject unknown operations, mutating tools without approval, destructive tools
without idempotency, and denied permissions before invocation. Assert
`PROJECTION_CAPABILITY_MISSING` and `PROJECTION_KIND_UNSUPPORTED` where
applicable. Assert an allowed tool calls the same binding as the HTTP projection
(one recorded invocation, one policy check).

- [x] **Step 2: Verify RED**

Run: `cargo test -p forge-agent --test capability_tools`
Expected: FAIL.

- [x] **Step 3: Implement projection**

Reuse existing approval, guardrail, ledger, cancellation, and trace primitives.
The tool descriptor is derived from the capability descriptor; the handler
re-checks policy once.

- [x] **Step 4: Verify**

```text
cargo test -p forge-agent
cargo test -p forge-agent-rig
```

Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-agent crates/contracts/forge-contracts
git commit -m "feat: project capabilities as Agent tools"
```

### Final Checkpoint

- [x] Admin projection adapter coexists with legacy `AdminResourceContribution`
- [x] Agent/capability tool adapter rejects unknown ops and unauthorized mutating
      tools before side effects
- [x] Plan 3B can consume the adapter without defining a parallel tool schema
- [x] CRM/Orders CRUD regressions green
- [x] Targeted gates green (`forge-admin-runtime` projection, `forge-agent`
      capability_tools, CRM/Orders); full `--workspace --all-features` deferred
      (Windows `windows` crate OOM under all-features — not a 4A regression)
