# Forge Platform Design And Plans

## Current Program (2026-12-04)

**Only Plan 0 is approved to execute.** Plans 1–5 are frozen until Plan 0's
Final Checkpoint passes; starting them early would build contracts on an
unverified composition layer. Plan 0 Tasks 1–6 are landed; remaining work is
docs/gates, ops safety, a11y, then Final Checkpoint (2026-12-04 review revision).

| Order | Plan | Status |
|---|---|---|
| 0 | [Release Readiness and Contract Fidelity](plans/2026-12-04-comprehensive-review-remediation.md) | **In progress** — Tasks 1–6 landed; docs/gates (Task 7+) next; `v0.1.0` only at Final Checkpoint |
| 1 | [Foundation Contracts](plans/2026-12-04-foundation-contracts-plan.md) | Blocked by Plan 0 |
| 2 | [Module Ecosystem](plans/2026-12-04-module-ecosystem-plan.md) | Blocked by Plan 0 Final Checkpoint and Plan 1 |
| 3A | [Model Gateway and Policy](plans/2026-12-04-model-gateway-plan.md) | 0.3; after Plan 0 Final Checkpoint; independent of Plans 1–2 |
| 3B | [AI Authoring and Conformance](plans/2026-12-04-ai-authoring-conformance-plan.md) | Split trains: **0.2 MCP** (Tasks 6–7, `AdminResourceSpec` only, after Plan 0 Final Checkpoint) · authoring 1–5 · **0.3 assistant** (8–12, needs Plan 2 Task 2 + 3A) · **0.4 KB** (13) |
| 4A | [Projections](plans/2026-12-04-projections-plan.md) | Blocked by Plan 1; **owns** Capability→Admin/Agent tool adapters (3B consumes) |
| 4B | [Worker Runtime](plans/2026-12-04-worker-runtime-plan.md) | Blocked by Plan 0 Final Checkpoint (single host); does not need Capability catalog |
| 4C | [Production Evidence](plans/2026-12-04-production-evidence-plan.md) | Blocked by 4A/4B |
| 5 | [Durable Agent Runs](plans/2026-12-04-durable-agent-runs-plan.md) | Blocked by Plans 1–4 (including 3B KB); optional `agent-run` feature |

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
