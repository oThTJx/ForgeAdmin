# Forge Platform Design And Plans

## Current Program (2026-12-04)

**Plan 0 Final Checkpoint is complete (`v0.1.0`).** Plans 1–5 are delivered on
`feature/projections` (ahead of `master`; merge/push only when asked). Full
`cargo test --workspace --all-features` / platform e2e remain deferred on
Windows (OOM).

| Order | Plan | Status |
|---|---|---|
| 0 | [Release Readiness and Contract Fidelity](plans/2026-12-04-comprehensive-review-remediation.md) | **Done** — Tasks 1–11 + Final Checkpoint; tag `v0.1.0` |
| 1 | [Foundation Contracts](plans/2026-12-04-foundation-contracts-plan.md) | **Done** — merged to `master` (`1ca817c`) |
| 2 | [Module Ecosystem](plans/2026-12-04-module-ecosystem-plan.md) | **Done** — Tasks 1–11 + Final Checkpoint (`1ca817c`) |
| 3A | [Model Gateway and Policy](plans/2026-12-04-model-gateway-plan.md) | **Done** — registry, routing, fallback, budgets, gateway/eval (`forge-model`) |
| 3B | [AI Authoring and Conformance](plans/2026-12-04-ai-authoring-conformance-plan.md) | **Done** — Tasks 1–13; host DI for assistant; 0.4 = MemoryKb + indexer (PG FTS reader later) |
| 4A | [Projections](plans/2026-12-04-projections-plan.md) | **Done** — Admin + Agent adapters (`a01384c`) |
| 4B | [Worker Runtime](plans/2026-12-04-worker-runtime-plan.md) | **Done** — `WorkerHost` + idle/`RoleRuntime` shutdown |
| 4C | [Production Evidence](plans/2026-12-04-production-evidence-plan.md) | **Done** (conditional) — baseline `9619c83`; advisories/full gate deferred |
| 5 | [Durable Agent Runs](plans/2026-12-04-durable-agent-runs-plan.md) | **Done** — Tasks 1–8; host `agent-run` → `PgRunStore` + `RunsGateway` |

**Review resolutions (2026-12-04):** 0.2 MCP tool names frozen to
`admin.list_resources` / `admin.describe_resource` / `admin.query_records` /
`admin.get_record`; assistant is **0.3 only**; MCP SDK is `rmcp`.

Program order and the single-contract rule live in the
[AI-Native Foundation Master](plans/2026-12-04-ai-native-foundation-master.md).

## Current Design

- [Release Readiness and Contract Fidelity](specs/2026-12-04-comprehensive-review-remediation.md)
- [AI-Native Foundation Design](specs/2026-12-04-ai-native-foundation-design.md)
- [Module Ecosystem Design](specs/2026-12-04-module-ecosystem-design.md)

## Vocabulary boundary

`Module / Bundle / Profile / Seam / Contribution` remain the only structural
nouns (see [STANDARDS.md](../STANDARDS.md) §0). External narrative may say
"typed contracts, compile-time trimming, fail-closed, single binary"; Capability,
Hook, and Projection are subordinate mechanisms, never new top-level nouns.

## Historical Platform Design

- [Forge Platform Foundation Design](specs/2026-12-01-forge-platform-foundation-design.md)

## Historical Implementation Plans

- [Master Execution Plan](plans/2026-12-01-forge-platform-foundation-master.md)
- [01 Foundation, Core Modules, and Extensions](plans/2026-12-01-forge-platform-01-foundation.md)
- [02 Data, Query, and Authorization](plans/2026-12-01-forge-platform-02-data-auth.md)
- [03 Admin Specification and Backend](plans/2026-12-01-forge-platform-03-admin-backend.md)
- [04 Frontend SDK and Shells](plans/2026-12-01-forge-platform-04-frontend.md)
- [05 Agent and Background Runtime](plans/2026-12-01-forge-platform-05-agent-background.md)
- [06 Tooling, Hardening, and Release](plans/2026-12-01-forge-platform-06-tooling-release.md)
