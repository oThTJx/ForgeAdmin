> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# AI-Native Foundation Master Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Evolve Forge into a code-first foundation where AI writes ordinary
production code, while deterministic Module, Seam, and Contribution contracts
make that code composable and safe. Capability contract metadata and typed
HTTP/Admin/CLI/Agent projections remain subordinate to those top-level nouns.

**Architecture:** The Kernel remains generic and does not depend on
`forge-contracts`. Capability descriptors and atomic descriptor/handler
bindings live in contracts; catalog construction and validation live in
composition or Profile assembly. Admin and Agent surfaces are projections.

**Tech Stack:** Rust 1.85+, Tokio, Forge Kernel/Contracts/Compose, Axum,
Postgres/sqlx, serde, React/TypeScript Admin, Vitest, PowerShell/Bash gates.

**Spec:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

## Global Constraints

- Vocabulary remains Module / Bundle / Profile / Seam / Contribution.
- First-class Modules live under `crates/modules/forge-module-*`.
- The Kernel must not depend on `forge-contracts`.
- Descriptors are derived from real code and paired with invokable bindings.
- Capability contract metadata is subordinate to Contribution; ADR-021's five
  top-level nouns remain unchanged.
- A Tool is a Projection, not a capability contract kind.
- Runtime behavior is deterministic; no prompt-generated API, SQL, or authz.
- CRUD is an optional product capability, not a foundation primitive.
- Profile enablement without a compiled feature fails closed.
- Every behavior change begins with a failing test.

## Review Focus

- A `CapabilityContribution` with either a descriptor or invoker missing must
  fail before migrations.
- Existing Job/Router/Migration/AdminResource Contributions remain valid
  without capability metadata during the first phase.
- A non-CRUD command must compose without Admin metadata.
- Capability catalog construction must not move into the Kernel.
- An Agent Tool must not bypass capability policy, approval, or trace rules.

## Plan Set

| Order | Plan | Outcome |
|---|---|---|
| 0 | `2026-12-04-comprehensive-review-remediation.md` | Launch gate: packaging, registry, single host, contract-driven UI |
| 1 | `2026-12-04-foundation-contracts-plan.md` | Capability descriptors, atomic bindings, catalog, preflight |
| 2 | `2026-12-04-module-ecosystem-plan.md` | `-api` contracts, pure hooks, namespaced migrations, strip proof |
| 3A | `2026-12-04-model-gateway-plan.md` | Model registry, purpose routing, fallback, budgets, telemetry, gateway passthrough |
| 3B | `2026-12-04-ai-authoring-conformance-plan.md` | Split: 0.2 AdminResourceSpec MCP · 0.3 assistant/skills · 0.4 KB |
| 4A | `2026-12-04-projections-plan.md` | Owns Capability→Admin/Agent tool adapters; 3B consumes |
| 4B | `2026-12-04-worker-runtime-plan.md` | Long-lived worker role (profile, no separate host) |
| 4C | `2026-12-04-production-evidence-plan.md` | Observability, compatibility, final baseline |
| 5 | `2026-12-04-durable-agent-runs-plan.md` | Durable runs: state machine, artifacts, review, case-analysis tracer |

Do not start Plan 1 before Plan 0's Final Checkpoint passes. Plans 2–4A must
consume Plan 1's `CapabilityDescriptor` / `CapabilityBinding` / catalog; they do
not define a second invocation ontology. Plan 4B may start only after Plan 0's
Final Checkpoint (single-host consolidation); it depends on Module/Job wiring,
not on the Capability catalog or Admin projections. Plan 3A starts after Plan 0
Final Checkpoint.
**Plan 3B Tasks 6–7 (0.2 MCP)** may start after Plan 0 Final Checkpoint and do
**not** require Plan 1 or 3A — they project four frozen meta tools from
`AdminResourceSpec` only. Plan 3B Tasks 8–12 (assistant) require Plan 2 Task 2
(`ModuleContext`) + 3A; capability-id tools require Plan 4A after Plan 1.

**Current authorization:** the historical `v0.1.0` tag exists; Plans 1–5 are
implemented and their full workspace/all-features tests pass with live Postgres.
The remaining Plan 0 gate caveat is the environment-blocked RustSec advisory
fetch. Every AI capability remains optional behind its Cargo feature.

## Plan-set review resolutions (2026-12-04)

Applied after the comprehensive plan review (see canvas
`2026-12-04-superpowers-plan-review`):

1. **0.2 MCP** projects four frozen `AdminResourceSpec` meta tools and does
   **not** depend on Plan 1. Capability-id tools wait for Plan 1 + Plan 4A.
2. **Assistant = 0.3 only.** Design MCP addendum no longer claims assistant in 0.2.
3. **Plan 4A owns** Capability→Admin/Agent adapters; **Plan 3B owns** MCP
   transport and assistant `ToolSource` composition.
4. **`v0.1.0`** is created only at Plan 0 Final Checkpoint.
5. **`rmcp`** is the MCP SDK decision.
6. ADR-022 noun map (Capability/Projection subordinate to Contribution) remains
   Plan 1 Task 1 work and does not block Plan 0.

## Contract reconciliation (2026-12-04 architecture review)

The plan set previously risked two parallel models: "Capability" (Plan 1) and a
module-level "interaction" vocabulary (module ecosystem draft). The rule is now:

```text
Capability      the only invokable contract (Command | Query | Event)
Binding         descriptor + typed handler, registered atomically
ModuleContext   typed execution context for direct Rust calls
Invoker         JSON boundary that converts CapabilityInvokeContext -> ModuleContext
- api crate     typed Rust surface other modules compile against
```

- A module's `-api` trait method and its capability binding call the **same
  implementation**; the invoker is a thin adapter, never a second code path.
- Direct module-to-module calls are typed and take `&ModuleContext`; projections
  (HTTP/Admin/CLI/Agent/MCP) go through the invoker with schema validation.
- Neither path duplicates authorization: the shared implementation re-checks
  policy once, from the context it receives.
- "Interaction" is retired as a top-level noun; use Capability kinds.
- **Compatibility exception:** AdminResource CRUD remains a compatibility
  projection in 0.1.x, and the 0.2 MCP meta tools project it. The Capability
  catalog is the only **new** invokable contract; it is not yet the only
  invokable surface. After Plan 1 + Plan 4A, capability-id tools are additive.

## Milestones

- [ ] **M0:** Release gate: binary boots outside the repo, one host, registry catalog, schema-driven UI.
- [x] **M1:** Capability descriptors, atomic bindings, catalog, and preflight pass.
- [x] **M2:** Module ecosystem: `-api` contracts, pure hooks, namespaced migrations, strip matrix.
- [x] **M3:** Model policy resolves by purpose; AI-authoring conformance and inspect diagnostics pass.
- [x] **M4:** Assistant (operator/customer) and Admin consume the Capability
      catalog; 0.2 MCP meta tools consume `AdminResourceSpec` as a compatibility
      projection, and join the catalog after Plan 1 + Plan 4A.
- [x] **M5:** Worker role and production evidence baseline recorded.
- [x] **M6:** Durable runs: case-analysis tracer with review, artifacts, and restart proof.

## Final Acceptance

- A non-Admin Module can add command/query capabilities and compose without
  editing the Kernel or Admin host wiring.
- A simple CRUD Module and an approval workflow both use the same foundation
  contracts.
- Removing a Module leaves no hidden host map or orphaned handler.
- `forge inspect --json` exposes the same graph used by startup validation.
- Kernel, contracts, runtime, adapter, Module, Profile, and Projection layers
  pass dependency gates.
- Every new semantic contract has a version and a compatibility test.
- The compatibility projection (`AdminResourceSpec` CRUD + 0.2 MCP meta tools)
  is documented as such and routes through the same policy/audit path.
