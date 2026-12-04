# Forge Platform Design And Plans

## Current Program (2026-12-04)

**Only Plan 0 is approved to execute.** Plans 1–4 are frozen until Plan 0's
checkpoints pass; starting them early would build contracts on an unverified
composition layer.

| Order | Plan | Status |
|---|---|---|
| 0 | [Release Readiness and Contract Fidelity](plans/2026-12-04-comprehensive-review-remediation.md) | **In progress** — v1 "complete" claim retracted; see the status table in the plan |
| 1 | [Foundation Contracts](plans/2026-12-04-foundation-contracts-plan.md) | Blocked by Plan 0 |
| 2 | [Module Ecosystem](plans/2026-12-04-module-ecosystem-plan.md) | Blocked by Plan 0 Tasks 1–3/6 and Plan 1 |
| 3A | [Model Gateway and Policy](plans/2026-12-04-model-gateway-plan.md) | 0.3; purpose routing, fallback, budgets, gateway passthrough |
| 3B | [AI Authoring and Conformance](plans/2026-12-04-ai-authoring-conformance-plan.md) | Blocked by 3A; read-only MCP in 0.2; agent substrate + skills + operator/customer surfaces in 0.3; knowledge base in 0.4 |
| 4A | [Projections](plans/2026-12-04-projections-plan.md) | Blocked by Plan 1 |
| 4B | [Worker Runtime](plans/2026-12-04-worker-runtime-plan.md) | Blocked by Plan 0 Task 3 (single host); does not need Capability catalog |
| 4C | [Production Evidence](plans/2026-12-04-production-evidence-plan.md) | Blocked by 4A/4B |
| 5 | [Durable Agent Runs](plans/2026-12-04-durable-agent-runs-plan.md) | Blocked by Plans 1–3; optional `agent-run` feature |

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
