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
| 3B | `2026-12-04-ai-authoring-conformance-plan.md` | Agent substrate, skills, tool sources, MCP, operator/customer surfaces, eval; knowledge base in 0.4 |
| 4A | `2026-12-04-projections-plan.md` | Admin/Agent projections of capabilities |
| 4B | `2026-12-04-worker-runtime-plan.md` | Long-lived worker role (profile, no separate host) |
| 4C | `2026-12-04-production-evidence-plan.md` | Observability, compatibility, final baseline |
| 5 | `2026-12-04-durable-agent-runs-plan.md` | Durable runs: state machine, artifacts, review, case-analysis tracer |

Do not start Plan 1 before Plan 0's release checkpoints pass. Plans 2–4A must
consume Plan 1's `CapabilityDescriptor` / `CapabilityBinding` / catalog; they do
not define a second invocation ontology. Plan 4B may start after Plan 0 Task 3
(single-host consolidation); it depends on Module/Job wiring, not on the
Capability catalog or Admin projections. Plan 3A starts after Plan 0; Plan 3B
depends on 3A for purpose-based model resolution.

**Current authorization:** Plan 0 only. Plans 1–4 are frozen until Plan 0's
checkpoints pass; the plan set is a program, not this week's task list.

Plan 5 depends on Plans 1–3 and stays blocked until the 0.3 assistant
checkpoints pass. Every AI capability (assistant, analytics, knowledge, MCP,
runs) is optional: a Cargo feature plus a profile section, absent by default.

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

## Milestones

- [ ] **M0:** Release gate: binary boots outside the repo, one host, registry catalog, schema-driven UI.
- [ ] **M1:** Capability descriptors, atomic bindings, catalog, and preflight pass.
- [ ] **M2:** Module ecosystem: `-api` contracts, pure hooks, namespaced migrations, strip matrix.
- [ ] **M3:** Model policy resolves by purpose; AI-authoring conformance and inspect diagnostics pass.
- [ ] **M4:** Assistant (operator/customer), Admin, and MCP read tools consume the same catalog.
- [ ] **M5:** Worker role and production evidence baseline recorded.
- [ ] **M6:** Durable runs: case-analysis tracer with review, artifacts, and restart proof.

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
