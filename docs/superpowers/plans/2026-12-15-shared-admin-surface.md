# SharedAdminSurface / Product Shell Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Product shells (mall/cms/crm) embed declared shell surfaces—platform shared admin (`identity.staff`, `dict.shared`) and dual-face domain embeds (`content.editorial` from CMS)—via sidebar projection + route allowlists, without cross-app tree projection or a configurable UI.

**Architecture:** One type `SharedAdminSurface` (any provider module). System and CMS contribute surfaces; App modules opt in via `shared_admin_surfaces()` with **host feature-gated includes**. `ProductShellIndex` drives `menus_tree` unions and `app_scope` allowlists. CMS remains a full App (`forge.app.cms`) and additionally exposes an embeddable surface for mall. Hosted (distribution) stays separate. Platform-admin console unchanged.

**Tech Stack:** Rust (`forge-admin-runtime`, `forge-module-system`, `forge-module-cms`, `forge-module-mall`, `forge-auth`, `forge-admin-server`), Axum, cargo test.

## Global Constraints

- Spec: `docs/superpowers/specs/2026-12-15-shared-admin-surface-design.md` (authoritative).
- No configurable include UI; no generic cross-app menu tree projection; no silent `app_key` switch.
- Menu primary ownership unchanged; `validate_menu_app_domain` unchanged.
- Platform admin console exception stays.
- Fail closed: unknown surface ids, unknown `menu_ids`, bad prefixes, duplicate ids.
- **Feature gate:** mall must not list `content.editorial` in includes unless `module-cms` is compiled/collected; missing surface def → boot fail if referenced.
- Prefer `-j1` for `forge-admin-server` if pagefile OOMs.
- Locked prefixes:
  - Identity/dict: `/admin/users`, `/admin/roles`, `/admin/depts`, `/admin/dict-types`, `/admin/dict-items`; CRUD `/admin/system.users`, `/admin/system.roles`, `/admin/system.depts`, `/admin/system.dict_types`, `/admin/system.dict_items` if mounted.
  - Content embed: `/admin/cms/content` (+ CMS resource `admin_route_prefix()` if distinct).

## File map

| File | Responsibility |
|---|---|
| `crates/runtime/forge-admin-runtime/src/shared_surface.rs` | `SharedAdminSurface` (+ `provider_id`) |
| `crates/modules/forge-module-system/src/product_shell.rs` | `ProductShellIndex` |
| `crates/modules/forge-module-system/src/lib.rs` | `identity.staff`, `dict.shared` |
| `crates/modules/forge-module-cms/src/lib.rs` | `content.editorial` def + cms product includes |
| `crates/modules/forge-module-mall/src/lib.rs` | includes (+ content when gated at host) |
| `crates/modules/forge-module-crm/src/lib.rs` | identity/dict includes |
| `apps/forge-admin/server/src/wiring/shared_surfaces.rs` | Collect defs/includes with cfg features |
| `apps/forge-admin/server/src/wiring/route_mount.rs` | Scope map + shell allowlist |
| `crates/runtime/forge-auth/src/extract.rs` | `evaluate_app_scope` + allowlist |
| `crates/modules/forge-module-system/src/routes/system/menus.rs` | Projection |
| Docs / i18n | ADR-030, UPGRADING, apps copy |

---

### Task 1: `SharedAdminSurface` type

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/shared_surface.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`

**Interfaces:**

```rust
pub struct SharedAdminSurface {
    pub id: String,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub provider_id: String,
    pub menu_ids: Vec<String>,
    pub route_prefixes: Vec<String>,
}
impl SharedAdminSurface {
    pub fn validate(&self) -> Result<(), String>;
}
```

- [ ] **Step 1: Failing tests** — empty id/provider; empty menus/prefixes; prefix `"/"`; ok case.
- [ ] **Step 2:** `cargo test -p forge-admin-runtime --lib shared_surface -- --nocapture` → FAIL.
- [ ] **Step 3: Implement** type + validate (`provider_id` non-empty; prefixes start with `/`, length > 1, ≠ `/`).
- [ ] **Step 4: PASS**
- [ ] **Step 5: Commit** `feat(admin-runtime): add SharedAdminSurface type`

---

### Task 2: `ProductShellIndex` builder

**Files:**
- Create: `crates/modules/forge-module-system/src/product_shell.rs`
- Modify: `crates/modules/forge-module-system/src/lib.rs`

**Interfaces:** as in prior plan (`build`, `get`, `with_ancestor_dirs`).

- [ ] **Step 1: Failing tests** — unknown include; mall shell merges staff + `/admin/users`; ancestor adds `system`; duplicate surface id fails.
- [ ] **Step 2: Implement**
- [ ] **Step 3: PASS**
- [ ] **Step 4: Commit** `feat(system): add ProductShellIndex for shell surfaces`

---

### Task 3: System + CMS surface defs and product opt-ins

**Files:**
- Modify: `forge-module-system`, `forge-module-cms`, `forge-module-mall`, `forge-module-crm`
- Create: `apps/forge-admin/server/src/wiring/shared_surfaces.rs`
- Wire build next to `AppCatalog` / `SystemState`

**System** `contributed_shared_admin_surfaces()` → `identity.staff`, `dict.shared` with locked prefixes (Global Constraints).

**CMS** `contributed_shared_admin_surfaces()` → one surface:

```rust
SharedAdminSurface {
    id: "content.editorial".into(),
    provider_id: MODULE_ID.into(),
    menu_ids: vec!["content.cms".into()],
    route_prefixes: vec!["/admin/cms/content".into(), /* plus admin_route_prefix if needed */],
    ...
}
```

**Opt-ins (module-level intent):**

```rust
// cms / crm
&["identity.staff", "dict.shared"]

// mall — list identity/dict in module; host ADDS content.editorial only under cfg(feature = "module-cms")
```

**Host `shared_surfaces.rs`:**

```rust
pub fn collected_shared_surface_defs() -> Vec<SharedAdminSurface> { /* system + cfg cms */ }
pub fn collected_product_surface_includes() -> Vec<(String /*app_key*/, Vec<String>)> {
  // mall includes: identity + dict + cfg cms → content.editorial
}
```

`known_menu_ids` must include system + cms seed ids when cms enabled.

- [ ] **Step 1: Implement defs/opt-ins/collection**
- [ ] **Step 2: Test** build with cms on → mall shell has `content.cms` + `/admin/cms/content`; document that cfg-off path is host-only (compile-time).
- [ ] **Step 3: Boot wires** `SharedProductShellIndex`
- [ ] **Step 4: Commit** `feat(modules): declare platform and content.editorial shell surfaces`

---

### Task 4: `menus_tree` projection

**Files:** `menus.rs`, `mod.rs` tests, `state.rs`

Logic: platform admin unchanged; else primary filter ∪ projected(+ancestors).

- [ ] **Step 1: Test** non-admin mall shell → has `system.users` + mall menu; no `system.tenants`.
- [ ] **Step 2: Test** mall shell with `content.editorial` → has `content.cms`.
- [ ] **Step 3: Implement** + empty index default for old tests.
- [ ] **Step 4: PASS**
- [ ] **Step 5: Commit** `feat(system): project shell surfaces into product menu trees`

---

### Task 5: `app_scope` harden + allowlist

**Files:** `forge-auth` `evaluate_app_scope`; `route_mount.rs`

```rust
pub fn evaluate_app_scope(
    user: &CurrentUser,
    route_app_key: &str,
    bound_allow_prefixes: Option<&BTreeSet<String>>,
    request_path: &str,
) -> AppScopeDecision
```

Host:
1. Register identity/dict hand routes → `PLATFORM_APP_KEY`.
2. Register `/admin/cms/content` → `forge.app.cms` (if not already via resources).
3. Layer passes shell allow prefixes for bound app.

- [ ] **Step 1: Auth unit tests** — mall + allow `/admin/users` → Allow; mall + platform route without allow → Denied; mall + allow `/admin/cms/content` + route_app cms → Allow.
- [ ] **Step 2: Implement** + fix call sites (`None` where N/A).
- [ ] **Step 3: PASS**
- [ ] **Step 4: Commit** `feat(admin): shell allowlists for embedded surface routes`

---

### Task 6: Docs + copy

- ADR-030: product shell, dual-face App vs Hosted, SharedAdminSurface.
- UPGRADING: behavior note (sidebar; identity routes scoped).
- Spec Status → Approved.
- i18n apps hint: 产品与宿主编目（只读）.

- [ ] **Step 1: Edit**
- [ ] **Step 2: Commit** `docs: product shells, dual-face CMS, SharedAdminSurface`

---

## Spec coverage

| Spec item | Task |
|---|---|
| Type + provider_id | T1 |
| ProductShellIndex | T2 |
| System surfaces | T3 |
| CMS `content.editorial` + feature-gated mall include | T3 |
| Dual-face / not Hosted | Docs T6 + T3 design |
| menus_tree projection (staff + content) | T4 |
| app_scope allowlist | T5 |
| ADR / UPGRADING | T6 |

## Self-review

- Domain embed and platform share **one** mechanism; Hosted unchanged for distribution.
- Mall⊂content is **surface opt-in**, not CMS tree projection onto mall.
- cfg gate prevents fail-closed boot when cms absent from binary.
- W1 “embedded in” UI still deferred.
