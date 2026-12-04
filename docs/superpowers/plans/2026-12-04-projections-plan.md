# Projections Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make Admin and Agent surfaces projections of the same contribution-bound
operation contracts.

**Architecture:** Admin remains an optional Runtime projection. Agent Tool is a
ProjectionKind referencing a command/query contract and reuses existing approval,
ledger, guardrail, and trace primitives.

**Tech Stack:** Forge Admin Runtime, Agent Runtime, Axum, serde/semver.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

## Global Constraints

- Projections cannot create a second business authority.
- Existing AdminResourceContribution behavior remains compatible.
- Non-CRUD capabilities compose without Admin metadata.
- Tool is a ProjectionKind, not a CapabilityKind.
- Runtime authorization remains deterministic.

## Review Focus

- A command can run without Admin.
- A capability may have both Admin and Agent projections without duplicated
  policy.
- Agent denial occurs before handler side effects.
- Existing CRM/Orders CRUD behavior does not regress.

---

### Task 1: Add Admin Projection Adapter

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/projection.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/contribution.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/meta.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/provider.rs`
- Modify: `apps/forge-admin/server/src/wiring/admin.rs`
- Test: `crates/runtime/forge-admin-runtime/tests/projection.rs`

**Interfaces:**
- `AdminProjection` references a contribution-bound operation and adds views or
  actions.
- `AdminResourceContribution` remains a supported compatibility projection.
- A command/query may have zero Admin projections.

- [ ] **Step 1: Write failing tests**

Test projected command visibility, no-Admin non-CRUD composition, and unchanged
legacy AdminResource CRUD.

- [ ] **Step 2: Verify RED**

Run: `cargo test -p forge-admin-runtime --test projection`
Expected: FAIL.

- [ ] **Step 3: Implement compatibility adapter**

Do not rewrite CRM/Orders as part of this task.

- [ ] **Step 4: Verify**

Run: `cargo test -p forge-admin-runtime -p forge-module-orders -p forge-module-crm`
Expected: PASS.

### Task 2: Add Agent Tool Projection

**Files:**
- Create: `crates/runtime/forge-agent/src/capability_tool.rs`
- Modify: `crates/runtime/forge-agent/src/tool.rs`
- Modify: `crates/runtime/forge-agent/src/run_context.rs`
- Modify: `crates/contracts/forge-contracts/src/agent/mod.rs`
- Test: `crates/runtime/forge-agent/tests/capability_tools.rs`

- [ ] **Step 1: Write failing tests**

Reject unknown operations, mutating tools without approval, destructive tools
without idempotency, and denied permissions before invocation. Assert
`PROJECTION_CAPABILITY_MISSING` and `PROJECTION_KIND_UNSUPPORTED` where
applicable.

- [ ] **Step 2: Verify RED**

Run: `cargo test -p forge-agent --test capability_tools`
Expected: FAIL.

- [ ] **Step 3: Implement projection**

Reuse existing approval, guardrail, ledger, cancellation, and trace primitives.

- [ ] **Step 4: Verify**

Run:

```text
cargo test -p forge-agent
cargo test -p forge-agent-rig
```

Expected: PASS.

