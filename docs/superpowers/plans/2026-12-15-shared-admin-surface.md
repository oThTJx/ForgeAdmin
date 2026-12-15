# SharedAdminSurface / Product Shell Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let product apps (mall/cms/crm) embed declared shared admin surfaces (`identity.staff`, `dict.shared`) in their sidebar and route allowlist—without cross-app menu projection or a configurable UI.

**Architecture:** `SharedAdminSurface` lives in `forge-admin-runtime`. System defines surfaces; App modules opt in via `shared_admin_surfaces()`. Host builds `ProductShellIndex` at boot. `menus_tree` unions primary-app menus with projected menu ids (+ ancestor dirs). `app_scope` treats identity HTTP prefixes as platform-owned, then allows them when the bound product’s shell includes the surface. Platform-admin console behavior unchanged.

**Tech Stack:** Rust (`forge-admin-runtime`, `forge-module-system`, `forge-auth`, `forge-admin-server`), Axum, existing menu/RBAC stack, cargo test / vitest only if UI copy changes.

## Global Constraints

- Spec: `docs/superpowers/specs/2026-12-15-shared-admin-surface-design.md` (authoritative).
- No configurable “include menus” UI in 应用管理; no generic cross-app menu projection; no silent `app_key` switch on click.
- Menu primary ownership (`resolve_menu_app_key`) unchanged; `validate_menu_app_domain` unchanged.
- Platform admin full-console exception (prior work) stays.
- Fail closed on unknown surface ids, unknown `menu_ids`, empty/invalid `route_prefixes`, duplicate surface ids.
- Prefer `-j1` for `forge-admin-server` tests if pagefile OOMs.
- Locked identity HTTP prefixes (hand routes today): `/admin/users`, `/admin/roles`, `/admin/depts`, `/admin/dict-types`, `/admin/dict-items`. Also allow CRUD defaults `/admin/system.users`, `/admin/system.roles`, `/admin/system.depts`, `/admin/system.dict_types`, `/admin/system.dict_items` if those resources are mounted.

## File map

| File | Responsibility |
|---|---|
| `crates/runtime/forge-admin-runtime/src/menu_seed.rs` (or new `shared_surface.rs`) | `SharedAdminSurface` type + export |
| `crates/modules/forge-module-system/src/product_shell.rs` (new) | `ProductShellIndex` build/lookup + projection helpers |
| `crates/modules/forge-module-system/src/lib.rs` | Define `identity.staff` / `dict.shared`; export shell types |
| `crates/modules/forge-module-{mall,cms,crm}/src/lib.rs` | `shared_admin_surfaces()` opt-in |
| `apps/forge-admin/server/src/wiring/shared_surfaces.rs` (new) | Collect definitions + includes (mirror `app_surfaces.rs`) |
| `apps/forge-admin/server/src/wiring/route_mount.rs` | Wire shell into `app_scope_layer`; register identity prefixes as platform |
| `crates/runtime/forge-auth/src/extract.rs` | Extend `evaluate_app_scope` with optional allowlist |
| `crates/modules/forge-module-system/src/routes/system/menus.rs` | Projected menus in `menus_tree` |
| `crates/modules/forge-module-system/src/routes/state.rs` | `SharedProductShellIndex` on system state |
| `docs/ADR/030-…`, `docs/UPGRADING.md`, i18n apps hint | W1 docs |

---

### Task 1: `SharedAdminSurface` type

**Files:**
- Create or extend: `crates/runtime/forge-admin-runtime/src/shared_surface.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs` (mod + re-export)
- Test: unit tests in `shared_surface.rs`

**Interfaces:**
- Produces:

```rust
pub struct SharedAdminSurface {
    pub id: String,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub menu_ids: Vec<String>,
    pub route_prefixes: Vec<String>,
}

impl SharedAdminSurface {
    pub fn validate(&self) -> Result<(), String>;
}
```

- [ ] **Step 1: Write failing tests** for `validate`: empty id; empty prefixes; prefix `""` or `"/"`; happy path.

- [ ] **Step 2: Run** `cargo test -p forge-admin-runtime --lib shared_surface -- --nocapture` → FAIL (missing type).

- [ ] **Step 3: Implement** type + `validate` (non-empty id; every prefix starts with `/`, len > 1, not equal to `/`; at least one prefix; at least one menu_id).

- [ ] **Step 4: Run tests → PASS**

- [ ] **Step 5: Commit**

```bash
git add crates/runtime/forge-admin-runtime/src/shared_surface.rs crates/runtime/forge-admin-runtime/src/lib.rs
git commit -m "feat(admin-runtime): add SharedAdminSurface type"
```

---

### Task 2: `ProductShellIndex` builder

**Files:**
- Create: `crates/modules/forge-module-system/src/product_shell.rs`
- Modify: `crates/modules/forge-module-system/src/lib.rs` (`mod product_shell; pub use …`)

**Interfaces:**
- Consumes: `&[SharedAdminSurface]`, slice of `(app_key: String, includes: Vec<String>)`, optional `known_menu_ids: &HashSet<String>` for seed validation
- Produces:

```rust
pub struct ProductShell {
    pub app_key: String,
    pub projected_menu_ids: BTreeSet<String>,
    pub allowed_route_prefixes: BTreeSet<String>,
}

pub struct ProductShellIndex {
    by_app: BTreeMap<String, ProductShell>,
}

impl ProductShellIndex {
    pub fn build(
        surfaces: &[SharedAdminSurface],
        product_includes: &[(String, Vec<String>)],
        known_menu_ids: &HashSet<String>,
    ) -> Result<Self, String>;

    pub fn get(&self, app_key: &str) -> Option<&ProductShell>;

    /// Expand projected leaf ids with ancestor dir ids present in `by_id`.
    pub fn with_ancestor_dirs(
        projected: &BTreeSet<String>,
        by_id: &HashMap<String, MenuRecord>,
    ) -> BTreeSet<String>;
}
```

Build rules:
1. Index surfaces by id; duplicate id → Err.
2. Each surface `validate()`; each `menu_id` ∈ `known_menu_ids`.
3. For each product include list: unknown surface id → Err; union that surface’s menu_ids and route_prefixes into the shell.
4. `with_ancestor_dirs`: walk `parent_id` while parent `menu_type == "dir"` (or any parent), insert ancestors into set (cycle-safe).

- [ ] **Step 1: Write failing unit tests** in `product_shell.rs`: unknown include fails; happy mall shell contains staff menus + `/admin/users`; ancestor expansion adds `system` for `system.users`.

- [ ] **Step 2: Run** `cargo test -p forge-module-system --lib product_shell -- --nocapture` → FAIL.

- [ ] **Step 3: Implement** builder + ancestor helper.

- [ ] **Step 4: Tests PASS**

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-system/src/product_shell.rs crates/modules/forge-module-system/src/lib.rs
git commit -m "feat(system): add ProductShellIndex for shared admin surfaces"
```

---

### Task 3: System surface definitions + product opt-ins

**Files:**
- Modify: `crates/modules/forge-module-system/src/lib.rs`
- Modify: `crates/modules/forge-module-mall/src/lib.rs`
- Modify: `crates/modules/forge-module-cms/src/lib.rs`
- Modify: `crates/modules/forge-module-crm/src/lib.rs`
- Create: `apps/forge-admin/server/src/wiring/shared_surfaces.rs`
- Modify: `apps/forge-admin/server/src/wiring/mod.rs` + call site that builds app catalog (e.g. `host.rs` / modules wiring) to also build shell index

**Interfaces:**
- System:

```rust
pub fn contributed_shared_admin_surfaces() -> Vec<SharedAdminSurface> {
    // identity.staff: menu_ids system.users, system.roles, system.depts
    //   prefixes: /admin/users, /admin/roles, /admin/depts,
    //             /admin/system.users, /admin/system.roles, /admin/system.depts
    // dict.shared: system.dicts
    //   prefixes: /admin/dict-types, /admin/dict-items,
    //             /admin/system.dict_types, /admin/system.dict_items
}
```

- Products:

```rust
pub fn shared_admin_surfaces() -> &'static [&'static str] {
    &["identity.staff", "dict.shared"]
}
```

- Host `collected_shared_surface_defs()` / `collected_product_surface_includes()` mirroring `app_surfaces.rs` feature gates.
- `known_menu_ids`: from contributed system (+ all modules) menu seed ids used at boot validation—at minimum system seeds’ ids.

Wire `ProductShellIndex::build` next to `AppCatalog::build`; store `Arc<ProductShellIndex>` on system `SystemState` / `SharedProductShellIndex` (add field + `FromRef` like `app_catalog`).

- [ ] **Step 1: Add opt-in + surface fns; compile host collection.**

- [ ] **Step 2: Unit test** (system lib or host): building index with mall include succeeds; bogus include `"nope"` fails.

- [ ] **Step 3: Boot path** passes real seed id set into `build`.

- [ ] **Step 4: Commit**

```bash
git commit -m "feat(modules): declare identity.staff/dict.shared and product opt-ins"
```

---

### Task 4: `menus_tree` projection

**Files:**
- Modify: `crates/modules/forge-module-system/src/routes/system/menus.rs`
- Modify: `crates/modules/forge-module-system/src/routes/system/mod.rs` (tests)
- Modify: `crates/modules/forge-module-system/src/routes/state.rs` if needed for `State<SharedProductShellIndex>`

**Interfaces:**
- Consumes: `SharedProductShellIndex`, existing `filter_menus_by_app` / platform-admin branch
- Logic:

```text
if platform_admin { listed as today }
else {
  primary = filter_menus_by_app(listed, bound, catalog)
  if let Some(shell) = shells.get(&bound) {
    let projected = with_ancestor_dirs(&shell.projected_menu_ids, &by_id)
    keep = primary ∪ listed.filter(id ∈ projected)
  } else { primary }
}
```

Deduplicate by id. Preserve RBAC via `authorized_menu_tree`.

- [ ] **Step 1: Failing test** `menus_tree_product_shell_includes_identity_staff`: non-admin, `app_key=forge.app.mall`, builtin or granted menus including projected ids + mall menu; assert tree contains `system.users` and `biz.mall` (or mall seed id); assert **not** `system.tenants` / `system.menus`.

  Build a `ProductShellIndex` in the test with mall → identity.staff menus only (minimal fixtures).

- [ ] **Step 2: Run test → FAIL** (users filtered out).

- [ ] **Step 3: Implement** projection branch; inject `State<SharedProductShellIndex>` (empty index in old tests via `ProductShellIndex::default()` / empty map).

- [ ] **Step 4: Existing `menus_tree_*` + new test PASS**

- [ ] **Step 5: Commit**

```bash
git commit -m "feat(system): project shared admin menus into product shell trees"
```

---

### Task 5: Harden `app_scope` + shell allowlist

**Files:**
- Modify: `crates/runtime/forge-auth/src/extract.rs` (`evaluate_app_scope`)
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs`
- Test: `forge-auth` extract tests + optional system/host test

**Interfaces:**
- Change to:

```rust
pub fn evaluate_app_scope(
    user: &CurrentUser,
    route_app_key: &str,
    bound_allow_prefixes: Option<&[String]>, // or &BTreeSet<String>
    request_path: &str,
) -> AppScopeDecision
```

Semantics:
1. platform_admin → Allow  
2. unbound → SelectionRequired  
3. bound == route_app_key → Allow  
4. else if any `bound_allow_prefixes` is prefix of `request_path` → Allow  
5. else Denied  

**Host layer:**
1. When building `app_scope: Vec<(prefix, app_key)>`, **also push** identity/dict hand routes with `PLATFORM_APP_KEY` (today many pass through unscoped—close that hole).  
2. `app_scope_layer` State becomes `(route_map, SharedProductShellIndex)` or parallel State extract.  
3. On Denied path candidate: look up `shells.get(bound).allowed_route_prefixes` and re-call evaluate with allowlist (or fold into one call).

- [ ] **Step 1: Update forge-auth tests** — mall-bound user + platform route_app_key + path `/admin/users` + allowlist containing `/admin/users` → Allow; without allowlist → Denied; `/admin/tenants` not in allowlist → Denied.

- [ ] **Step 2: Implement** signature + host wiring.

- [ ] **Step 3: Fix all `evaluate_app_scope` call sites** (pass `None` for allowlist where unused).

- [ ] **Step 4: Tests PASS** (`cargo test -p forge-auth --lib evaluate_app_scope`)

- [ ] **Step 5: Commit**

```bash
git commit -m "feat(admin): allow shared-surface routes under product app_scope"
```

---

### Task 6: Docs + copy (W1 slice)

**Files:**
- Modify: `docs/ADR/030-module-kind-and-app-scope.md` — Product shell / SharedAdminSurface bullet  
- Modify: `docs/UPGRADING.md` — short section, no DB migration  
- Modify: `docs/superpowers/specs/2026-12-15-shared-admin-surface-design.md` — Status → Approved  
- Modify: `apps/forge-admin/web/src/core/i18n/locales/{zh,en}/system.ts` — apps hint: 产品与宿主编目（只读）

- [ ] **Step 1: Edit docs/i18n**

- [ ] **Step 2: Commit**

```bash
git commit -m "docs: document product shells and SharedAdminSurface"
```

---

## Spec coverage

| Spec item | Task |
|---|---|
| `SharedAdminSurface` type | T1 |
| `ProductShellIndex` + ancestor dirs | T2 |
| system surfaces + mall/cms/crm opt-in | T3 |
| `menus_tree` projection | T4 |
| `app_scope` allowlist + harden hand routes | T5 |
| ADR / UPGRADING / apps copy | T6 |
| No cross-app projection / no config UI | Global + omitted |
| Platform admin exception preserved | T4/T5 keep early Allow |

## Self-review

- Exact prefixes locked in Global Constraints from current `routes/mod.rs`.  
- `evaluate_app_scope` gains path+allowlist (required for shell); all call sites must be updated.  
- Hand routes currently unscoped—T5 hardens them to platform then re-opens via shell (intentional, not lazy).  
- W1 menu-admin “embedded in” UI deferred (spec allows); not in this plan.
