> **Historical.** Completed plan/spec. Paths and commands may be stale; current code and live docs win. Authority: `docs/STANDARDS.md`.

# Module Ecosystem Implementation Plan (0.2 + 0.3 analytics seam)

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:executing-plans` in this session. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Turn modules into real business capabilities — contract crates, capability contracts, pure hook points, namespaced migrations, one host, and a strip that removes tables, routes, menus, and component imports.

**Architecture:** `<name>-api` is the only crate others may import. Every cross-module call takes a `ModuleContext` and is classified as Query, Command, or Event; there is no shared transaction across module-owned tables. Hooks are pure policy sets resolved before `initialize`. `modules.toml` is the single module table; CI checks Cargo, features, bundles, registry, and contract versions against it.

**Tech Stack:** Rust 1.85+, Tokio, Axum adapter, Postgres/sqlx, semver, serde_json, React 18, TypeScript, Ant Design Pro, Vitest, Node check scripts.

**Spec:** `docs/superpowers/specs/2026-12-04-module-ecosystem-design.md`

**Depends on:** Plan 0 Final Checkpoint (embedded profile, link-time registry,
single host, schema-derived Admin resources); Plan 1 Tasks 3–6
(`CapabilityDescriptor`, `CapabilityBinding`, catalog). Do not start before both
pass.

**Status:** 0.2 track. Tasks 1–10 are 0.2; Task 11 (metrics/analytics) is the
0.3 seam that the assistant consumes. Optional dependencies, module links, and
crates.io publishing are deferred.

## Global Constraints

- Direction: `consumer → provider-api ← provider`; implementation crates are never imported by other modules.
- Every cross-module entry point takes `&ModuleContext` first and re-checks authorization.
- Commands are idempotent; the provider owns the transaction; callers never assume cross-module atomicity.
- Events are versioned in `-api`, published through the outbox, and consumed idempotently.
- Hooks are pure: no DB, IO, clock, or ambient state.
- `module_id` is `forge.module.*`; `contract_version` equals the `-api` crate version.
- `profile.toml` is authoritative; unsatisfiable feature sets fail at startup.
- No runtime native loading, per-tenant module sets, or Odoo-style model inheritance.
- Every behavior change starts with a failing test.

## Review Focus

- A module call cannot bypass the provider's authorization by using a system actor.
- A command retried with the same key never double-writes.
- A module that has run migrations cannot be silently dropped from a profile.
- A stripped module leaves no table, route, column, or imported component.
- A third module extends distribution without any edit to distribution's source.

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Context threading makes contracts noisy | Med | One parameter; test helpers; no context in pure hook methods |
| Pure-hook rule blocks a real use case | Med | Documented escape hatch: event consumer or module dependency |
| `modules.toml` drifts from Cargo | High | Blocking `check-modules` in CI; fixture tests |
| Migration namespace changes a live ledger | High | New key column; host ledger untouched; dev backfill only |
| UI stripping remains best-effort | Med | Generated component registry; strip test asserts no import |

## Open Questions

- Does the host rename (`forge-admin-server` → `forge-host`) happen in 0.2 or 1.0?
  Decided: defer the rename; only roles/profiles change in 0.2.
- Module links / cross-module read models: 0.3, not this plan.

---

### Task 1: Module Table and Layout Check

**Files:**
- Create: `modules.toml`
- Create: `scripts/check-modules.mjs`
- Modify: `scripts/ci.sh`
- Modify: `apps/forge-admin/server/Cargo.toml` (feature declaration source stays, now checked)
- Test: `scripts/check-modules.fixtures/` (valid + three invalid fixtures)

**Interfaces:**
- `modules.toml` entry:

```toml
[[module]]
id = "forge.module.distribution"
crate = "forge-module-distribution"
api = "forge-module-distribution-api"
contract_version = "0.2.0"
feature = "module-distribution"
requires = []
```

- `node scripts/check-modules.mjs` exits non-zero when a Cargo member, host
  feature, bundle row, registry id, or contract version disagrees with the table.
- `feature` is the exact Cargo feature name. Existing `orders` / `crm` keep their
  names; new modules use `module-<name>` unless the table records an exception.

- [x] **Step 1: Write the failing check test**

Fixture where `module-mall` exists in `modules.toml` but not in the host's
`Cargo.toml`; run the script; expect exit 1 naming the feature.

- [x] **Step 2: Run RED**

Run: `node scripts/check-modules.mjs --fixture missing-feature`
Expected: FAIL.

- [x] **Step 3: Implement the table and checker**

Parse `modules.toml`; read workspace members, host features, `bundles/*.bundle.toml`,
and the registry id list from `forge-admin --list-modules` (Plan 0 Task 2); compare.
No code generation and no second registry source.

- [x] **Step 4: Wire into CI and verify**

Run: `node scripts/check-modules.mjs && cargo test -p forge-compose`
Expected: PASS on repo, FAIL on fixtures.

- [x] **Step 5: Commit**

```bash
git add modules.toml scripts
git commit -m "chore: single module table with CI drift check"
```

### Task 2: Module Context and Capability Bindings

**Files:**
- Create: `crates/kernel/forge-kernel/src/core/context.rs`
- Modify: `crates/kernel/forge-kernel/src/core/mod.rs`
- Modify: `crates/kernel/forge-kernel/src/core/id.rs` (`TenantId`)
- Modify: `crates/kernel/forge-kernel/src/module/descriptor.rs` (`ModuleDependency`, `depends_on_contract`)
- Modify: `crates/contracts/forge-contracts/src/capability/binding.rs` (add `ModuleContext::from_invoke`)
- Test: `crates/kernel/forge-kernel/tests/module_context.rs`, `crates/contracts/forge-contracts/tests/context_bridge.rs`

**Interfaces:**
- Consumes Plan 1: `CapabilityDescriptor`, `CapabilityBinding`, `CapabilityInvokeContext`.
- Produces:

```rust
pub struct TenantId(pub String); // kernel core::id, validated non-empty

pub enum ActorKind { User, Job, Agent, System { module: ModuleId } }

pub struct ModuleContext {
    pub identity: forge_kernel::core::Identity,
    pub tenant: Option<TenantId>,
    pub trace_id: String,
    pub actor: ActorKind,
}

impl ModuleContext {
    pub fn from_invoke(ctx: CapabilityInvokeContext, actor: ActorKind) -> Self;
    pub fn system(module: ModuleId, trace_id: impl Into<String>) -> Self;
    pub fn require_user(&self) -> Result<&forge_kernel::core::Identity, ModuleError>;
}

pub enum ModuleDependencyKind { Required, Optional }
pub struct ModuleDependency {
    pub id: ModuleId,
    pub kind: ModuleDependencyKind,
    pub contract_req: Option<String>,
}
impl ModuleDescriptor {
    pub fn depends_on_contract(mut self, id: impl Into<ModuleId>, req: impl Into<String>) -> Self;
}
```

- The `-api` typed method takes `&ModuleContext`; the capability invoker converts
  `CapabilityInvokeContext` and calls the same method. No second implementation.

- [x] **Step 1: Write the failing context tests**

Assert `from_invoke` carries identity and trace, system actors are distinguishable,
`require_user` rejects a system actor, and a typed `-api` method and its binding
reach the same recorded call.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-kernel --test module_context && cargo test -p forge-contracts --test context_bridge`
Expected: FAIL.

- [x] **Step 3: Implement context and the bridge**

`IdempotencyKey` is a newtype over `String` with a length bound; no UUID
generation inside the kernel.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-kernel -p forge-contracts`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/kernel/forge-kernel crates/contracts/forge-contracts
git commit -m "feat: module context bridges capabilities and typed calls"
```

### Task 3: Hook Sets and Pure Hook Contract

**Files:**
- Create: `crates/kernel/forge-kernel/src/module/hook.rs`
- Modify: `crates/kernel/forge-kernel/src/module/mod.rs`, `src/module/registrar.rs`
- Test: `crates/kernel/forge-kernel/tests/hook_set.rs`

**Interfaces:**

```rust
pub struct HookSet<T> { pub items: Vec<T> }
impl<T> HookSet<T> { pub fn new(item: T) -> Self; pub fn merge(&mut self, other: Self); }
impl<'a> ModuleRegistrar<'a> {
    pub fn add_hook<T: Send + Sync + 'static>(&mut self, item: T) -> ModuleResult<()>;
}
```

- `add_hook::<Arc<dyn Trait>>(impl)` yields `HookSet<Arc<dyn Trait>>`.
- Purity is a documented contract plus review rule; no IO types are available in
  the hook trait's signature.

- [x] **Step 1: Write the failing test**

Three modules register `Arc<dyn Rule>`; assert order of insertion and that one
module can register twice.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-kernel --test hook_set`
Expected: FAIL.

- [x] **Step 3: Implement and document purity**

Add a `//!` section in `hook.rs` stating the purity rule and its escape
hatch (event consumer).

- [x] **Step 4: Verify**

Run: `cargo test -p forge-kernel`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/kernel/forge-kernel
git commit -m "feat: typed hook sets with purity rule"
```

### Checkpoint: after Tasks 1–3

- [x] `check-modules` gates the repo; context and hook tests pass
- [x] Human review of `ModuleContext` and the purity rule before module APIs exist

### Task 4: Distribution Provider

**Files:**
- Create: `crates/modules/forge-module-distribution-api/{Cargo.toml,src/lib.rs}`
- Create: `crates/modules/forge-module-distribution/{Cargo.toml,src/lib.rs,src/pg.rs}`
- Modify: `Cargo.toml`, `modules.toml`
- Test: `crates/modules/forge-module-distribution/tests/contract.rs`

**Interfaces:**

```rust
// -api
pub enum ApiError {
    Forbidden,
    NotFound,
    Invalid(String),
    Conflict(String),
    Internal(String),
}

pub trait DistributionService: Send + Sync {
    fn plan_for(&self, ctx: &ModuleContext, buyer_id: &str, total_cents: i64)
        -> Result<DistributionPlan, ApiError>;
    fn accrue(&self, ctx: &ModuleContext, key: &IdempotencyKey, order_id: &str,
              total_cents: i64) -> Result<AccrualId, ApiError>;
}
pub trait DistributionHook: Send + Sync + 'static {
    fn code(&self) -> &'static str;
    fn priority(&self) -> i32 { 0 }
    fn commission_bps(&self, total_cents: i64, base_bps: u32) -> u32;
}
pub type DistributionHooks = HookSet<Arc<dyn DistributionHook>>;

/// Explicit surface list so conformance can prove every public method has a binding.
pub trait DistributionSurface {
    fn capability_ids() -> &'static [&'static str];
}
```

- `accrue` is idempotent by `key`; duplicate key returns the original id.
- Registers two capabilities bound to the same trait methods:
  `distribution.plan_for` (Query, ReadOnly) and `distribution.accrue`
  (Command, Mutating, idempotency Required, audit Required).
- Everything reads `DistributionHooks` in `initialize`; default 1000 bps.
- On success `accrue` publishes `distribution.accrued` v1 through the outbox
  (schema lives in `-api`, payload carries `accrual_id`, `order_id`, `bps`).
- Contributes menu, `distribution.plan` resource, `distribution_accrual` table.

- [x] **Step 1: Write the failing contract test**

Query returns 1000 bps; `accrue` twice with the same key returns one accrual row
and the same id. Implement `DistributionSurface::capability_ids()` with
`["distribution.plan_for", "distribution.accrue"]`; the conformance test asserts
every listed id has a `CapabilityBinding` in the catalog. Adding a third public
method without updating the list and the binding fails the test (the
module-level enforcement of the spec's "no public -api method without a
binding" rule).

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-module-distribution`
Expected: FAIL.

- [x] **Step 3: Implement provider**

No hook IO; commission computed from inputs only.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-module-distribution`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/modules/forge-module-distribution Cargo.toml modules.toml
git commit -m "feat: distribution provider with idempotent command"
```

### Task 5: Mall Consumer

**Files:**
- Create: `crates/modules/forge-module-mall/{Cargo.toml,src/lib.rs}`
- Modify: `Cargo.toml`, `modules.toml`
- Test: `crates/modules/forge-module-mall/tests/order_commission.rs`

**Interfaces:**
- Consumes `DistributionService` through DI (`Inject<Arc<dyn DistributionService>>`).
- Descriptor: `depends_on("forge.module.distribution")`,
  `depends_on_contract("forge.module.distribution", "^0.2")`, `requires("distribution")`.
- Registers `mall.order.create` (Command, Mutating, idempotency Required) bound to
  the same handler the HTTP route calls.
- Order flow: insert `mall_order` (own tx) → call `accrue` with
  `IdempotencyKey(format!("order:{}", order_id))`; on error, enqueue a retry job
  with the same key.

- [x] **Step 1: Write the failing flow test**

10 000 cents yields `commission_bps = 1000`, one accrual row; a retried order
does not double-accrue.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-module-mall`
Expected: FAIL.

- [x] **Step 3: Implement the module**

Mall never reads distribution tables; it only calls the contract.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-module-mall -p forge-module-distribution`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/modules/forge-module-mall Cargo.toml modules.toml
git commit -m "feat: mall consumes distribution contract idempotently"
```

### Task 6: Affiliate Hook

**Files:**
- Create: `crates/modules/forge-module-affiliate/{Cargo.toml,src/lib.rs}`
- Modify: `Cargo.toml`, `modules.toml`
- Test: `crates/modules/forge-module-affiliate/tests/hook.rs`

**Interfaces:**
- Depends on `distribution-api` only.
- `registrar.add_hook::<Arc<dyn DistributionHook>>(Arc::new(CpsRule { bps: 1200 }))`.
- `CpsRule` is pure; duplicate code `"cps"` fails startup.

- [x] **Step 1: Write the failing hook test**

With affiliate enabled, 10 000 cents → 1200 bps; duplicate registration → startup
error naming `"cps"`.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-module-affiliate`
Expected: FAIL.

- [x] **Step 3: Implement the extender**

No edit to distribution is allowed; the test compiles against `-api` only.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-module-affiliate -p forge-module-distribution`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/modules/forge-module-affiliate Cargo.toml modules.toml
git commit -m "feat: affiliate extends distribution via pure policy"
```

### Checkpoint: after Tasks 4–6

- [x] Tracer bullet runs with query, command, and hook paths
- [x] Affiliate has no dependency on the distribution implementation
- [x] Human review of the `-api` surface before freeze

### Task 7: Dependency-Aware Resolution and Contract Versions

**Files:**
- Modify: `crates/compose/forge-compose/src/{patch.rs,types.rs,error.rs,lib.rs}`
- Test: `crates/compose/forge-compose/tests/dependencies.rs`

**Interfaces:**
- Consumes Task 2: `ModuleDependency`, `depends_on_contract`.
- `resolve_with_catalog(profile, bundles, describe)` expands required
  dependencies and appends auto-added modules.
- Errors: `MissingDependency`, `DisabledDependency`, `ContractMismatch`.
- `enable = false` keeps the row but skips it; an enabled consumer of a disabled
  provider fails.

- [x] **Step 1: Write the failing tests**

Mall-only profile → distribution before mall; disabled provider → error;
`^0.3` against `0.2.0` → `ContractMismatch` naming both versions.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-compose --test dependencies`
Expected: FAIL.

- [x] **Step 3: Implement expansion and checks**

Reuse kernel topological order; do not duplicate graph logic.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-compose`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/compose crates/kernel
git commit -m "feat: resolve module dependencies and contract versions"
```

### Task 8: Namespaced Migrations and Removal Guard

**Files:**
- Modify: `crates/runtime/forge-data/src/migration.rs`
- Modify: `apps/forge-admin/server/src/database/migrations.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/contribution.rs` (`MigrationFragment` gains `module_id`, `local_version`)
- Test: `crates/runtime/forge-data/tests/module_ledger.rs`, `apps/forge-admin/server/tests/removal_guard.rs`

**Interfaces:**
- Ledger key `(module_id, local_version)`; host rows use `module_id = "forge.host"`.
- Apply order: host ledger first, then modules in topological order.
- Removal guard: on startup, if the ledger contains a module absent from the
  profile, fail with `module <id> has applied migrations; add a removal migration`.

- [x] **Step 1: Write the failing ledger test**

Two modules with overlapping local versions apply in dependency order; rerun is
a no-op; removing a migrated module fails startup.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-data --test module_ledger`
Expected: FAIL.

- [x] **Step 3: Implement namespaced ledger and guard**

Dev-only backfill for existing local databases; published versions untouched.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-data -p forge-admin-server`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-data crates/contracts apps/forge-admin/server
git commit -m "feat: namespace module migrations and guard removal"
```

### Task 9: Strip Matrix and Module UI Packaging

**Files:**
- Modify: `apps/forge-admin/server/Cargo.toml`, `src/wiring/modules.rs`
- Create: `apps/forge-admin/web/src/admin/modules/<name>/` for mall/distribution UI
- Modify: `apps/forge-admin/web/scripts/generate-admin-spec.mjs` (generated component registry)
- Modify: `docs/STANDARDS.md` §4 and `scripts/check-admin-frontends.mjs`
- Create: `scripts/check-strip-matrix.ps1` (+ `.sh` twin)
- Test: `apps/forge-admin/server/tests/strip_matrix.rs`

**Interfaces:**
- Host features follow `modules.toml`; `module-mall` includes `module-distribution`.
- Module UI stays inside the existing `src/spec → src/admin` layer:
  `src/admin/modules/<name>/`. `src/registry.tsx` keeps its path and is generated
  from the active schema; unlisted module folders are not imported.
- Strip matrix builds `base`, `mall`, `full` and asserts table/route/menu/column/
  component-import sets.

- [x] **Step 1: Write the failing strip test**

With mall: resource `mall.order`, route `/admin/mall/*`, table `mall_order`,
component import present. Without mall (row removed): all four absent.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-admin-server --test strip_matrix`
Expected: FAIL.

- [x] **Step 3: Implement feature gating, UI packaging, registry**

Migrations and admin resources come from contributions only; no host DDL.

- [x] **Step 4: Add the matrix script and verify**

Run: `powershell -File scripts/check-strip-matrix.ps1`
Expected: PASS for all three builds.

- [x] **Step 5: Commit**

```bash
git add apps/forge-admin crates/modules scripts
git commit -m "feat: prove module stripping end to end"
```

### Task 10: UI Slots, Boundary Gate, Authoring Guide

**Files:**
- Modify: `crates/contracts/forge-contracts/src/admin/` (additive `slots` in schema)
- Modify: `crates/runtime/forge-admin-runtime/src/` (`UiSlotContribution`)
- Modify: `crates/modules/forge-module-distribution/src/lib.rs` (commission tab slot)
- Create: `apps/forge-admin/web/src/admin/slots/SlotRenderer.tsx`
- Modify: `scripts/check-dep-edges.ps1/.sh`, `docs/STANDARDS.md`
- Create: `docs/MODULE-AUTHORING.md`
- Test: `apps/forge-admin/web/tests/admin/slots.test.ts`, dep-edges negative fixture

**Interfaces:**
- `UiSlotContribution { slot, component_key, order }`; schema gains additive
  `slots`; `<SlotRenderer slot="mall.order.detail" />`.
- Adding `slots` changes the Admin schema checksum: regenerate
  `apps/forge-admin/web/src/spec/admin-schema.json` with
  `cargo run -p forge-admin-server --bin export-admin-schema --features orders,crm`
  and commit it in this task. CI's checksum comparison is the proof.
- Dep rule: `forge-module-*` may depend on platform crates and other modules'
  `-api` only.
- Authoring guide: descriptor, contract, hook purity, metrics, assistant tool
  annotations, migrations, admin, UI, tests, strip checklist, capability matrix
  (identity/org/authz/audit/files/jobs/events/workflow/search/analytics/
  observability).

- [x] **Step 1: Write the failing slot and boundary tests**

Slot appears only with distribution enabled; a fixture where mall depends on
distribution impl fails `check-dep-edges` naming both crates.

- [x] **Step 2: Run RED**

Run: `pnpm --filter forge-admin-web exec vitest run tests/admin/slots.test.ts` and
`powershell -File scripts/check-dep-edges.ps1 --fixture bad-module-dep`
Expected: FAIL.

- [x] **Step 3: Implement slots, gate, and guide**

Keep the schema change additive; no major bump.

- [x] **Step 4: Verify**

Run: `pnpm --filter forge-admin-web test && powershell -File scripts/check-dep-edges.ps1`
Expected: PASS on repo, FAIL on fixture.

- [x] **Step 5: Commit**

```bash
git add crates apps scripts docs
git commit -m "feat: UI slots and enforced module boundaries"
```


### Task 11: Metric Contributions and Analytics Capability (0.3)

**Files:**
- Create: `crates/contracts/forge-contracts/src/analytics/{mod.rs,descriptor.rs,query.rs}`
- Create: `crates/runtime/forge-analytics/{Cargo.toml,src/lib.rs,src/compile.rs,src/pg.rs}`
- Modify: `Cargo.toml`, `crates/modules/forge-module-distribution-api/src/lib.rs`,
  `crates/modules/forge-module-mall/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs` (install metrics + capabilities)
- Test: `crates/runtime/forge-analytics/tests/query.rs`,
  `crates/modules/forge-module-mall/tests/metrics.rs`

**Interfaces:**

```rust
pub struct LocalizedText { pub default: String, pub zh_cn: Option<String>, pub en_us: Option<String> }
pub enum MetricUnit { Count, Money, Ratio }
pub enum MetricAgg { Count, Sum(String), Avg(String) }
pub struct DimensionDescriptor { pub key: String, pub label: LocalizedText }
pub struct FilterDescriptor { pub key: String, pub operators: Vec<String> }
pub struct TimeRange { pub from_unix: i64, pub to_unix: i64, pub timezone: String }

pub struct MetricDescriptor {
    pub id: String,                 // "mall.orders.count"
    pub title: LocalizedText,
    pub synonyms: Vec<String>,
    pub unit: MetricUnit,           // Count | Money | Ratio
    pub aggregation: MetricAgg,     // Count | Sum(field) | Avg(field)
    pub time_field: String,
    pub dimensions: Vec<DimensionDescriptor>,
    pub filters: Vec<FilterDescriptor>,
    pub policy: CapabilityPolicy,
}

pub struct MetricContribution {
    pub metrics: Vec<MetricDescriptor>,
    pub handler: Arc<dyn MetricHandler>,
}

pub struct MetricQuery {
    pub metric: String,
    pub range: TimeRange,
    pub dimensions: Vec<String>,
    pub filters: Vec<(String, String, String)>, // field, operator, value
}
pub struct MetricResult {
    pub metric: String,
    pub value: serde_json::Value,
    pub row_count: u64,
    pub sql_hash: String,
}
pub trait MetricHandler: Send + Sync {
    fn query(&self, ctx: &ModuleContext, req: MetricQuery)
        -> Result<MetricResult, ApiError>;
}
```

- Baseline metrics (`count`, `new`, numeric `sum`) are derived from
  `AdminResourceSpec` when a module declares none.
- `forge-analytics` registers `analytics.query` and `analytics.snapshot` as
  Query capabilities; it compiles metric + dimension + range into parameterized
  SQL with row/field scope, read-only, row cap, timeout, and a SQL hash.
- Time ranges use the profile timezone; the model never emits SQL.

- [x] **Step 1: Write the failing analytics test**

Seed three orders "today" in `Asia/Shanghai`; assert `analytics.snapshot` reports
`mall.orders.count = 3` and `system.users.new` for the same range. Shift the
profile timezone to UTC and assert the boundary changes.

- [x] **Step 2: Run RED**

Run: `cargo test -p forge-analytics --test query`
Expected: FAIL (crate/contract missing).

- [x] **Step 3: Implement descriptor, compiler, runtime, and module metrics**

Distribution exposes `distribution.commission`; mall exposes `mall.orders.count`
and `mall.gmv`. Unauthorized metrics are absent from the descriptor list.

- [x] **Step 4: Verify**

Run: `cargo test -p forge-analytics -p forge-module-mall -p forge-module-distribution`
Expected: PASS.

- [x] **Step 5: Commit**

```bash
git add crates/runtime/forge-analytics crates/contracts crates/modules apps Cargo.toml
git commit -m "feat: governed metrics and analytics capability"
```

### Final Checkpoint (0.2 ecosystem + 0.3 analytics seam)

- [x] Tracer bullet, strip matrix, and boundary gate green in CI
- [x] `-api` surface frozen with an ADR note; pure-hook rule documented
- [x] Removal guard prevents silently dropping a migrated module
- [x] `analytics.snapshot` answers "today" in the profile timezone with scoped metrics
- [x] Roadmap records 0.3: module links, HTTP MCP, operator/customer assistant, optional deps
