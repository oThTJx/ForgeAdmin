# Forge Platform Design And Plans

## Current Program (2026-12-07) — Scorecard gap closure

Three parallel tracks close architecture / security / docs gaps from the project
scorecard. **Specs + plans are written; code lands in order C → B → A.**

| Order | Track | Spec | Plan | Status |
|---|---|---|---|---|
| C | Docs / DX hardening | [design](specs/2026-12-07-docs-dx-hardening-design.md) | [plan](plans/2026-12-07-docs-dx-hardening.md) | **Ready to implement** (no WebAuthn status flip) |
| B | WebAuthn login MFA + tenant sample | [design](specs/2026-12-07-enterprise-auth-tenancy-design.md) | [plan](plans/2026-12-07-enterprise-auth-tenancy.md) | **Ready (post-review)** — `peek` + `challenge_id`; supersedes Q4 |
| A | Host / system thinning + `*-api` | [design](specs/2026-12-07-host-system-thinning-design.md) | [plan](plans/2026-12-07-host-system-thinning.md) | **Ready (post-review)** — recipients→messaging; audience stays host; enterprise_auth waits on B |

Live norms remain [`STANDARDS.md`](../STANDARDS.md). Module-author path:
GETTING-STARTED → STANDARDS §0 → AUTHORING → MODULE-AUTHORING → TESTING.

## Prior Program (2026-12-04) — AI-native foundation

**Plan 0 retains the `v0.1.0` tag; full workspace all-features tests now pass
with a live Postgres.** The remaining release-gate caveat is the external
RustSec advisory fetch, which is unavailable on the current DNS/network.

| Order | Plan | Status |
|---|---|---|
| 0 | [Release Readiness and Contract Fidelity](plans/2026-12-04-comprehensive-review-remediation.md) | **Conditional** — Tasks 1–11 landed; full all-features tests pass; external RustSec fetch blocked |
| 1 | [Foundation Contracts](plans/2026-12-04-foundation-contracts-plan.md) | **Done** — merged to `master` (`1ca817c`) |
| 2 | [Module Ecosystem](plans/2026-12-04-module-ecosystem-plan.md) | **Done** — Tasks 1–11 + Final Checkpoint (`1ca817c`) |
| 3A | [Model Gateway and Policy](plans/2026-12-04-model-gateway-plan.md) | **Done** — registry, routing, fallback, budgets, gateway/eval (`forge-model`) |
| 3B | [AI Authoring and Conformance](plans/2026-12-04-ai-authoring-conformance-plan.md) | **Done** — capability tools, PG conversations, PG FTS, HTTP MCP, and host-backed stdio MCP |
| 4A | [Projections](plans/2026-12-04-projections-plan.md) | **Done** — Admin + Agent adapters (`a01384c`) |
| 4B | [Worker Runtime](plans/2026-12-04-worker-runtime-plan.md) | **Done (code)** — `PgJobQueue` + `WorkerHost` + idle/`RoleRuntime` shutdown; live PG evidence conditional |
| 4C | [Production Evidence](plans/2026-12-04-production-evidence-plan.md) | **Conditional** — baseline `9619c83`; advisories/full gate deferred |
| 5 | [Durable Agent Runs](plans/2026-12-04-durable-agent-runs-plan.md) | **Done** — host execution, PG dedupe, object-store artifacts, review recovery, and case-analysis tracer |

**Review resolutions (2026-12-04):** 0.2 MCP tool names frozen to
`admin.list_resources` / `admin.describe_resource` / `admin.query_records` /
`admin.get_record`; assistant is **0.3 only**; MCP SDK is `rmcp`.

Program order and the single-contract rule live in the
[AI-Native Foundation Master](plans/2026-12-04-ai-native-foundation-master.md).

## Current Design

- [Docs / DX Hardening](specs/2026-12-07-docs-dx-hardening-design.md)
- [Enterprise Auth + Tenancy](specs/2026-12-07-enterprise-auth-tenancy-design.md) (supersedes completeness Q4)
- [Host / System Thinning](specs/2026-12-07-host-system-thinning-design.md)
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
