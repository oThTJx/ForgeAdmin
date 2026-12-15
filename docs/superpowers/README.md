# Forge Platform Design And Plans

## Foundation Program (2026-12-14) — Multi-tenancy as a mandatory dimension

The [design](specs/2026-12-14-multi-tenancy-foundation-design.md) and
[ADR-031](../ADR/031-foundational-multi-tenancy.md) make tenant a mandatory
dimension: `single|multi`, membership authority, hybrid template→clone RBAC,
scoped settings/grants (no empty-string global), and tenant propagation through
jobs/outbox/audit/notifications/messaging/storage/AI. `single` pins `default`.
Cutover hardening (not deferred debt): `Global` allowlist, session rotation,
settings write ACL + DB revision + audit, scoped API keys, tenant-bound
realtime, **Postgres RLS in MT3**, store APIs take concrete `TenantId`.
Engineering posture: best practice over shortcuts; no intentional foundation
debt.

| Order | Track | Spec | Plan | Status |
|---|---|---|---|---|
| MT1 | Identity, membership, session, API keys | same design | [plan](plans/2026-12-14-multi-tenancy-mt1-identity-membership.md) | **Implemented** |
| MT2 | Template→clone RBAC, menus, scoped settings | same design | [plan](plans/2026-12-14-multi-tenancy-mt2-rbac-settings.md) | **Implemented** |
| MT3 | Data plane, envelopes, realtime, **Postgres RLS** | same design | [plan](plans/2026-12-14-multi-tenancy-mt3-data-plane.md) | **Implemented** |
| MT4 | Gates, seeds, frontend, closeout | same design | [plan](plans/2026-12-14-multi-tenancy-mt4-gates-seeds-frontend.md) | **Implemented** |

All four MT tracks are on master under [ADR-031](../ADR/031-foundational-multi-tenancy.md).
Authoritative ops: [`ops/MULTI-TENANCY.md`](../ops/MULTI-TENANCY.md). Spec/plan
files below keep the original design narrative; do not treat their “current
state” paragraphs or `off|required` / `SingleTenant` wording as live guidance.

### Program order and schema cutover (historical)

```
W1a -> (W1b, W1c, MT1) -> (MT2, MT3) -> (W2, W3) -> (W4, MT4)
```

That order was the cutover sequence; it is complete. Later schema work uses
versioned migrations ([ADR-033](../ADR/033-versioned-migrations.md)), not
another full recreate wave.

## Current Program (2026-12-14) — Module kind, Hosted modules, app scope

The [design](specs/2026-12-14-module-kind-app-scope-design.md) and
[ADR-030](../ADR/030-module-kind-and-app-scope.md) give every Module a product
kind and make an application an authorization scope, not runtime module
loading. W1a lands metadata and preflight only; order/affiliate deletion is
W1b, the mall/distribution flip is W2, menu roots are W1c, and multi-app access
is W3.

| Order | Track | Spec | Plan | Status |
|---|---|---|---|---|
| W0 | Decision and docs | [design](specs/2026-12-14-module-kind-app-scope-design.md) | [ADR-030](../ADR/030-module-kind-and-app-scope.md) | **Accepted** |
| W1a | Module kind + preflight | same ADR | [plan](plans/2026-12-14-module-kind-w1a.md) | **Implemented** |
| W1b | Delete orders / affiliate / hook slot | same ADR §6 | [plan](plans/2026-12-14-module-kind-w1b-deletions.md) | **Implemented** |
| W1c | Application menu roots | same ADR §4 | [plan](plans/2026-12-14-app-menu-roots-w1c.md) | **Implemented** |
| W2 | Mall ↔ distribution outbox flip | same ADR §2 | [plan](plans/2026-12-14-mall-distribution-w2.md) | **Implemented** |
| W3 | Application access scope (reads MT2 settings) | same ADR §4–§5 | [plan](plans/2026-12-14-app-access-scope-w3.md) | **Implemented** |
| W4 | Application catalog + e2e closeout | same ADR §4, §7 | [plan](plans/2026-12-14-app-catalog-w4.md) | **Implemented** |

Kind rename (2026-12-15): `ModuleKind::Plugin` → `Hosted` (wire `"hosted"`,
app-catalog `data.hosted`). Spec/plan prose that still says Plugin is historical;
[ADR-030](../ADR/030-module-kind-and-app-scope.md) is authoritative.

## Current Program (2026-12-15) — Application shell composition (four-axis)

Approved design (v2): **deploy / Product (tenant) / App shell / Hosted plugin**. Keep
mainstream **App** / `forge.app.*`. Add **AdminRouteScope** (default-deny),
**ShellPack** + `ApplicationSurface.includes`, synthetic sidebars. Product is
tenant entitlement (`products.toml`), not an ADR-021 noun. Supersedes
SharedAdminSurface / CapabilityPack-only plans.

| Order | Track | Spec | Plan | Status |
|---|---|---|---|---|
| A (W0–W1) | Admin route scope + ShellPack projection | [design](specs/2026-12-15-shared-admin-surface-design.md) (Approved) | [Plan A](plans/2026-12-15-admin-route-scope-and-shell-packs.md) | **Implemented** |
| B (W2–W3) | Tenant Product entitlement | same | [Plan B](plans/2026-12-15-tenant-product-entitlement.md) | **Implemented** |

## Current Program (2026-12-10, parallel track A) — Jobs reliability

Execution safety lands before run history and transactional enqueue. Plan A
replaces minute matching with durable `next_fire_at` scheduling and fences every
delivery with a lease token + delivery cap.

The 2026-12-10 Jobs and AI assistant programs are independent parallel tracks;
each can be approved and implemented on its own.

| Order | Track | Spec | Plan | Status |
|---|---|---|---|---|
| A | Durable scheduler + delivery fencing | [design](specs/2026-12-10-jobs-reliability-design.md) | [plan](plans/2026-12-10-jobs-execution-safety.md) | **Implemented** — claim/delivery fencing, durable `next_fire_at`, migrations 25/26; Pg integration probes remain opt-in |
| B | Job run history + operability | same design, §9 | [plan](plans/2026-12-10-jobs-operability.md) | **Implemented** — `forge_job_runs` + mig 27, Admin runs API/UI, metrics, `task.purge_job_runs`; Pg run probes remain opt-in |
| C | Transactional enqueue via outbox | same design, §10 | [plan](plans/2026-12-10-jobs-transactional-enqueue.md) | **Implemented** — `job.enqueue_requested` listener; payment settle/reconcile/refund first batch |

## Current Program (2026-12-10, parallel track B) — AI assistant hardening

**Execution baseline (2026-12-11):** AI Plans A–D are on `master` (merged).
`OutcomeUnknown` terminalize + B11/B12 contracts landed after the merge.
Connection test no longer claims auth success from secret presence (egress
URL check only; live provider probe still skipped). Checkpoint F (PostgreSQL
+ process kill + SSE reconnect) is still open; Plan C2 (Phase 2 deepening)
is planned only. Treat plan checkboxes as implementation history, not a
re-run queue.

| Order | Track | Spec | Plan | Status |
|---|---|---|---|---|
| P0 | Truthful kernel | [design](specs/2026-12-10-ai-assistant-hardening-design.md) | [Plan A](plans/2026-12-10-ai-assistant-hardening-phase0.md) | **Implemented (merged)** - Checkpoint F open |
| P1 | Governed capabilities | same design, §9 | [Plan B](plans/2026-12-10-ai-assistant-governance.md) | **Implemented (merged)** - live provider probe still skipped |
| P2 | Product surface | same design, §5.10, §9 | [Plan C](plans/2026-12-10-ai-assistant-experience.md) | **Implemented (merged)** - Phase 2b in Plan C2 |
| P3 | Operational excellence | same design, §7, §9 | [Plan D](plans/2026-12-10-ai-assistant-operations.md) | **Implemented (merged)** - SLO wiring pending |

The four plans are sequential capability phases. P1 starts after P0's
end-to-end scenario is green; P2 after P1's policy gates. P3 has two streams:
D1/D2 (observability) start after P0; D3–D6 (release gates) start after B10.
They are deliberately separate review units; do not merge them into one branch.

### Open review findings (2026-12-11)

- **P0 release gate:** Checkpoint E is the memory walking skeleton; Checkpoint F
  (PostgreSQL + process kill + SSE reconnect) remains open.
- **OutcomeUnknown:** fixed — terminal `RunFailed` is written, `active_run_id`
  is cleared, and explicit reconcile/recover still works.
- **B11/B12:** B12 (`id`/`Last-Event-ID`/`gap`/`ping`/`stream_timeout`) landed;
  B11 landed `If-Match`/`ETag`/typed `version_conflict`. Connection test reports
  honest skip for auth/generation and validates egress URL only; live provider
  I/O probe remains future work.
- **Phase 2 deepening:** store seams, LISTEN streams, partial unique index, KB
  status, search/profile, and message parts have tasks in
  [Plan C2](plans/2026-12-11-ai-assistant-phase2b.md).
- **SLO gaps:** Plan D D1/D2 specify an event-append histogram and a cost
  coverage denominator; wiring them is still pending.

## Current Program (2026-12-09) — AI runtime convergence

Three converged tracks replaced the old AI policy and assistant loop while
keeping one Capability, routing and Agent execution authority.

| Order | Track | Spec | Plan | Status |
|---|---|---|---|---|
| A | Unified model gateway | [design](specs/2026-12-09-unified-ai-model-gateway-design.md) | [plan](plans/2026-12-09-unified-ai-model-gateway.md) | **Implemented** — focused provider-free suites pass; the historical checklist is not a status record |
| B | Module boundary unification | [design](specs/2026-12-09-module-boundary-unification-design.md) | [plan](plans/2026-12-09-module-boundary-unification.md) | **Implemented** — live legacy-database rehearsal remains an upgrade check |
| C | Assistant runtime completion | [design](specs/2026-12-09-ai-assistant-runtime-completion-design.md) | [plan](plans/2026-12-09-ai-assistant-runtime-completion.md) | **Full gates pass; completion conditional** — durable attempts, fail-closed context, atomic run creation and retention tombstones landed; full 46-case executable matrix and backup-restore rehearsal remain open |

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

- [AI Assistant Hardening](specs/2026-12-10-ai-assistant-hardening-design.md)
- [Unified Model Gateway](specs/2026-12-09-unified-ai-model-gateway-design.md)
- [Module Boundary Unification](specs/2026-12-09-module-boundary-unification-design.md)
- [AI Assistant Runtime Completion](specs/2026-12-09-ai-assistant-runtime-completion-design.md)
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
