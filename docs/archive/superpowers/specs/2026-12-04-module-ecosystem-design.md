> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Module Ecosystem Design (0.2)

**Date:** 2026-12-04  
**Status:** Revised after architecture review (v2)  
**Depends on:** `docs/superpowers/specs/2026-12-04-comprehensive-review-remediation.md`  
**Related:** `docs/superpowers/specs/2026-12-04-ai-native-foundation-design.md`

## 1. Intent

Forge is a **business module ecosystem with per-project composition**:

- a **Module** is a reusable business capability with its own tables, contract,
  menus, migrations, and tests;
- modules declare **strong dependencies** and **pure hook points** instead
  of copying each other;
- a **Project** is a Profile that selects a subset; all modules are developed in
  one workspace, and a project ships only what it enables;
- stripping removes tables, routes, menus, columns, and component imports.

Success for 0.2 is one tracer bullet — **distribution (provider) + mall
(consumer) + affiliate (extender)** — plus a build that proves a profile without
mall contains no mall table, route, or UI.

## 2. Decisions

**D1 — Compile-time cut, profile authority.** The delivered artifact is built per
project with Cargo features; `profile.toml` remains the single authority. Runtime
never loads native code. `enable = false` is a development/staging switch only
(see D7).

**D2 — Strong dependency + pure hook points.** A consumer may call a provider's
contract directly. Hook points carry **pure policy only** (no IO, no DI);
anything needing IO is a normal module dependency or an event consumer.
Optional dependencies use optional Seams and land after the tracer bullet.

**D3 — One deployment per project.** No per-tenant module sets in 0.x; schema
conventions reserve a tenant dimension.

**D4 — Every cross-module call is a capability.** A public `-api` method carries
a `CapabilityDescriptor` (Command, Query, or Event) with effect, idempotency,
audit, and policy metadata via a `CapabilityBinding`. Direct Rust calls are typed;
projections go through the JSON invoker; both call the same implementation.
There is **no shared transaction across two module-owned tables**; multi-step
atomicity belongs to the platform workflow engine (saga + compensation).

**D5 — Contract version is separate from implementation version.** `-api` crate
version = `contract_version`; implementation version moves independently.
Compose validates contract constraints; Cargo path dependencies do not, so the
check is explicit.

**D6 — One host binary.** Profiles and roles are runtime inputs; a new project
adds `apps/<project>/profile.toml`, not a fourth `main.rs`.

**D7 — Disabling a migrated module is not a rollout feature.** `enable = false`
is supported only before the module's migrations run on a database. After that,
removal requires an explicit data-retention decision and a removal migration.

## 3. Terms

| Term | Meaning | Physical form |
|------|---------|---------------|
| **Module** | Business capability with lifecycle | `crates/modules/forge-module-<name>` |
| **Contract crate** | The only surface other modules compile against | `crates/modules/forge-module-<name>-api` |
| **Hook point** | Pure policy set a provider exposes | Trait + `HookSet<T>` from kernel |
| **Capability** | Invokable Command / Query / Event contract | `CapabilityBinding` (Plan 1) |
| **Seam** | Named dependency surface a module provides or requires; not invokable | `ModuleDescriptor.provides/requires` |
| **Bundle** | Reusable ordered module set | `bundles/*.bundle.toml` |
| **Profile** | A project's selection | `apps/<project>/profile.toml` |
| **Project** | Deployment: profile + binary + database | `apps/<project>` |

## 4. Module anatomy

```text
forge-module-distribution-api/     # traits, DTOs, events, hook trait
forge-module-distribution/         # Module impl, SQL, admin, migrations, jobs
forge-module-mall/                 # depends on distribution-api only
web/src/admin/modules/<name>/      # per-module UI, imported by generated registry
```

Rules:

1. Implementation crates are never dependencies of other modules (CI enforced).
2. The `-api` crate version equals `contract_version`; a breaking change is a
   major bump plus an ADR.
3. A module's UI lives in `web/src/admin/modules/<name>/`; the SPA registry is
   generated from the active schema, so a stripped module imports no component.
4. A module owns its tables; no module reads or writes another module's tables.

## 5. Capability execution model

Plan 1 (`foundation-contracts`) owns `CapabilityDescriptor`, `CapabilityBinding`,
and the catalog. This plan supplies the typed Rust surface and the business
semantics. **Two entry surfaces, one implementation:**

```rust
// -api: typed surface for Rust consumers
pub trait DistributionService: Send + Sync {
    fn plan_for(&self, ctx: &ModuleContext, buyer_id: &str, total_cents: i64)
        -> Result<DistributionPlan, ApiError>;
    fn accrue(&self, ctx: &ModuleContext, key: &IdempotencyKey, order_id: &str,
              total_cents: i64) -> Result<AccrualId, ApiError>;
}
```

- `ModuleContext` is the typed execution context (identity, tenant, trace,
  actor); it converts from `CapabilityInvokeContext` at the JSON boundary.
- Every public `-api` method registers a `CapabilityBinding` carrying kind
  (Command/Query/Event), effect class, idempotency, audit, and policy. The
  invoker calls the **same** method; there is no second code path.
- Authorization is re-checked inside the shared implementation. A system actor is
  explicit (`ActorKind::System { module }`) and audited; a module call is never a
  trust escalation.

| Capability kind | Transaction | Retry |
|-----------------|-------------|-------|
| Query | none assumed | safe |
| Command | provider owns it | safe by idempotency key |
| Event | publisher's tx + outbox | at-least-once, consumer dedupes |

Hard rules:

- No cross-module transaction; no synchronous module call inside another module's
  DB transaction.
- Events are versioned in the `-api` crate and published through the outbox.
- A public `-api` method without a capability binding fails conformance review
  and the conformance test in Task 4 (the distribution provider is the first
  fixture).
- Anything needing IO cannot be a hook; it is a capability or an event
  consumer.

Rationale: Medusa isolates modules and orchestrates across them with workflows;
Spring Modulith couples modules through events. Odoo's shared ORM with `_inherit`
gives stronger ergonomics but couples every module to one runtime and makes
upgrades expensive; we deliberately reject that trade.

## 6. Hook points: pure policy only

```rust
pub trait DistributionHook: Send + Sync + 'static {
    fn code(&self) -> &'static str;
    fn priority(&self) -> i32 { 0 }
    fn commission_bps(&self, order_total_cents: i64, base_bps: u32) -> u32;
}
```

- Hooks are constructed before DI exists, so they **must be pure**: no DB,
  no HTTP, no clock, no ambient state. Anything needing IO is an event consumer
  or a full module dependency.
- Ordering: `priority` ascending, then module id, then `code`; duplicate `code`
  fails startup.
- The provider depends only on its own `-api`; extenders depend on the same
  `-api`. Registration happens for all modules before any `initialize`.

## 6A. Metrics and assistant tool annotations (0.3)

**Metrics are governed query definitions, owned by modules.** A module
contributes `MetricDescriptor` (id, synonyms, unit, aggregation, time field,
dimensions, filters, policy) plus a handler. Baseline `count` / `new` / numeric
`sum` are derived from `AdminResourceSpec` when no explicit metric exists, so
every enabled module can answer "今天有多少 X" without hand-written metrics.

```text
mall.orders.count       count, time=created_at, dims=[status, channel]
mall.gmv                sum(paid_amount), time=paid_at, dims=[channel]
system.users.new        count, time=created_at, dims=[source]
distribution.commission sum(commission_cents), time=accrued_at
```

- `forge-analytics` compiles metric + dimension + time range into parameterized
  SQL, enforcing row/field scope, read-only, row limits, and timeouts; returns a
  SQL hash. The model never writes SQL.
- `analytics.snapshot` and `analytics.query` are registered as Query
  capabilities, so the assistant and MCP pick them up with no extra wiring.

**Assistant tool annotations are optional contributions.** A module may annotate
a capability for assistant use:

```text
AssistantToolContribution {
  capability_id, audiences: [Operator, Customer],
  synonyms, examples, confirmation: None | Confirm | Approval, result_view
}
```

Modules never depend on the assistant runtime. Unannotated capabilities remain
internal (MCP only). The assistant acts as the current principal; annotations
grant visibility, never permission. Scenario bundles (skills) live in project
config, not in module code.

## 7. Composition, versioning, stripping

**Single module table.** `modules.toml` at the repo root is the only place that
declares id, crate, api crate, contract version, feature, and required features.
CI (`scripts/check-modules.mjs`) verifies Cargo members, host features, bundle
rows, `forge-admin --list-modules` output, and contract versions all agree.

**Cargo features mirror the table.** Host feature `module-<name>` enables the
implementation crate and includes the features of its required modules. A profile
that cannot be satisfied fails startup with the module id.

**Migrations are namespaced.** Ledger key is `(module_id, local_version)`; the
host's frozen `1..N` ledger stays intact. Fragments apply in module topological
order after the host ledger. No global magic numbers per module.

**Stripping matrix.** CI builds `base`, `mall`, `full` and asserts the resource,
route, table, menu, and component-import sets differ exactly as declared.

## 8. Contract versioning

| Field | Meaning | Checked by |
|-------|---------|-----------|
| `contract_version` | `-api` crate semver; hook traits included | compose preflight |
| `version` | implementation semver | compose preflight |
| `depends_on_contract(id, "^0.2")` | consumer requirement | compose preflight |

The `depends_on_contract` builder lives on `ModuleDescriptor` in the kernel
(Task 2); compose owns only the resolution/validation pass (Task 7).

Adding a method with a default is additive; removing or retyping is major.

## 9. Host

One binary (`forge-admin-server`, renamed at 1.0) owns profile resolution, roles
(api / worker / scheduler), and serving. MCP is a separate `forge-mcp` binary.
`api-minimal` and `worker` become **profiles**, not crates. A new project adds a
profile directory, not a host.

## 10. Tracer bullet

```text
distribution  provides "distribution"; owns plans, default 1000 bps
mall          requires "distribution"; order create queries plan, then commands accrue
affiliate     depends on distribution-api; registers a pure CPS rule (1200 bps)
```

Demonstrates: strong dependency, pure hook without provider edits, command
idempotency, and stripping.

## 11. Non-goals

- Runtime native plugin loading or hot swap.
- Per-tenant module sets.
- Odoo-style runtime model inheritance.
- Cross-module transactions.
- Visual module builder.
- crates.io publication (0.2 workspace only).
- Module links / cross-module read models (0.3; reporting works through queries
  until then).

## 12. References

- **Medusa v2** — module isolation, module links, workflow orchestration:
  <https://docs.medusajs.com/resources/medusa-container-resources>
- **Odoo** — `depends`, `_inherit` model/view extension: <https://www.odoo.com/documentation>
- **ABP** — `[DependsOn]`, Contracts/Application layering: <https://abp.io/docs/latest/framework/architecture/modularity/basics>
- **Spring Modulith** — allowed dependencies + domain events: <https://docs.spring.io/spring-modulith/reference/>
- **DeepSeek Harness / Cordis** — profile → bundle → patch, service-driven
  activation: composition semantics only.
- **Rust `dynamic-plugin`** — why runtime native plugins are not chosen:
  <https://docs.rs/dynamic-plugin>

## 13. Acceptance (executable)

1. Tracer bullet: mall order 10 000 cents accrues 1000 bps; with affiliate,
   1200 bps; affiliate compiles without the distribution implementation crate.
2. `scripts/check-dep-edges` rejects a module importing another module's impl or
   tables, and `check-modules` rejects feature/profile/table drift.
3. A profile without mall: no `mall_order` table, no `/admin/mall/*`, no mall
   columns, no mall component import.
4. Mall without distribution fails preflight with
   `missing dependency: forge.module.distribution`; contract mismatch fails with
   both versions named.
5. Duplicate hook `code` fails startup; ordering is deterministic.
6. A command retried with the same idempotency key does not double-accrue.
7. Removing a module that has run migrations is rejected unless a removal
   migration is present (D7).
8. `api-minimal` and `worker` run from the same binary via `--profile`, with no
   duplicate host code.

## 14. Risks

| Risk | Impact | Mitigation |
|------|--------|------------|
| Context threading makes APIs verbose | Med | `ModuleContext` is one parameter; helpers for tests |
| Pure-hook rule rejected by future needs | Med | Escape hatch is an event consumer, not a stateful hook |
| Single-host consolidation disrupts release | High | Land it in the release plan before module work; keep profiles |
| Migration namespacing vs existing ledger | High | New key column, host ledger untouched; one-time backfill for dev DBs |
| `modules.toml` drifts from Cargo | Med | CI check is blocking; no generation magic |
