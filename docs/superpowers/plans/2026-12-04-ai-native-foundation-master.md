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
| 1 | `2026-12-04-foundation-contracts-plan.md` | Contribution contract metadata, atomic bindings, catalog, preflight |
| 2 | `2026-12-04-ai-authoring-conformance-plan.md` | Module conformance, inspect JSON, authoring docs, AI acceptance |
| 3A | `2026-12-04-projections-plan.md` | Admin/Agent projections |
| 3B | `2026-12-04-worker-runtime-plan.md` | Long-lived Worker Profile |
| 3C | `2026-12-04-production-evidence-plan.md` | Observability, compatibility, final baseline |

Do not start Plans 2 or 3A/3C until Plan 1's contribution-bound contract and
catalog interfaces are merged and stable. Plan 3B may start after M2 because it
depends on Module/Job contracts, not Admin projection migration.

## Milestones

- [ ] **M1:** Contribution-carried contract metadata and layer boundaries are authoritative.
- [ ] **M2:** Atomic capability contribution and catalog validation pass.
- [ ] **M3:** AI-authoring conformance and inspect diagnostics pass.
- [ ] **M4:** Admin and Agent consume one capability contract.
- [ ] **M5:** Foundation acceptance baseline is recorded.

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

