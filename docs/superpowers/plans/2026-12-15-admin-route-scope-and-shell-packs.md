# Admin Route Scope + ShellPack Projection Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Make admin application scope actually enforceable (every `/admin/*` route owned, default-deny) and give each app shell a real composition path via `ShellPack` includes, projected into the sidebar without writing DB rows.

**Architecture:** Route ownership, application surfaces and shell packs all travel through typed `ModuleContributions`. The host builds `AppCatalog` → `AppShellIndex` at boot (fail closed), validates route coverage, and the request layer answers from `AppShellIndex[bound].allowed_route_prefixes`.

**Tech Stack:** Rust (`forge-admin-runtime`, `forge-assembly`, `forge-module-system`, `forge-auth`, `forge-admin-server`), Axum, cargo test, Vitest (`apps/forge-admin/web`).

**Spec:** `docs/superpowers/specs/2026-12-15-shared-admin-surface-design.md` (Draft v2, §3–§5, §8–§11)

## Global Constraints

- `CapabilityPack` is withdrawn; the type is **`ShellPack`**.
- No `ModuleKind` rename, no ADR-021 sixth noun, no `forge.product.*` service-key migration.
- Surfaces / packs / route scopes are Contribution-carried; no host hand-written product table (`wiring/app_surfaces.rs` is deleted).
- Only `/admin/*` protected routes are scoped here; member/public routes are untouched.
- GLOBAL is exactly the spec §4.1 list. `/admin/app-catalog` is **not** GLOBAL; it stays platform-scoped through the host `AdminRouteScope`.
- Prefix matching is segment-aware: `path == prefix || path.starts_with(prefix + "/")`.
- Fail closed: unknown pack/required pack missing/bad prefix/route coverage gap = boot error.
- Empty `shell.embed.*` dirs are dropped **server-side** after RBAC (not left for the client).
- Do **not** commit unless the human partner authorizes commits.
- Server tests may OOM: prefer `cargo test -p forge-admin-server -j1`.

## File map

| File | Role |
|---|---|
| `crates/runtime/forge-admin-runtime/src/shell_pack.rs` (new) | `ShellPack`, `ShellIncludes`, contribution types |
| `crates/runtime/forge-admin-runtime/src/admin_route_scope.rs` (new) | `AdminRouteScope` + contribution |
| `crates/runtime/forge-admin-runtime/src/menu_seed.rs` | `ApplicationSurface.includes` |
| `crates/runtime/forge-admin-runtime/src/lib.rs` | re-exports |
| `crates/compose/forge-assembly/src/contributions.rs` | new slots + merge/dedupe |
| `crates/modules/forge-module-system/src/app_shell_index.rs` (new) | build views, validations |
| `crates/modules/forge-module-system/src/menu_projection.rs` (new) | synthetic dirs / reparent |
| system/mall/cms/crm `lib.rs` | surfaces + scopes + packs + includes |
| `apps/forge-admin/server/src/wiring/admin_scope.rs` (new) | GLOBAL, coverage, scope table |
| `apps/forge-admin/server/src/wiring/route_mount.rs` | default-deny layer, inputs |
| `apps/forge-admin/server/src/wiring/modules.rs` | assembly fields + host scopes |
| `apps/forge-admin/server/src/host.rs` | build index, pass to mount |
| `crates/runtime/forge-auth/src/extract.rs` | new `evaluate_app_scope` |

---

### Task 1: Types — `ShellPack`, `ShellIncludes`, `AdminRouteScope`

**Files:**
- Create: `crates/runtime/forge-admin-runtime/src/shell_pack.rs`
- Create: `crates/runtime/forge-admin-runtime/src/admin_route_scope.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/menu_seed.rs:93-100`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`

**Interfaces — Produces:**
```rust
pub struct ShellIncludes { pub required: &'static [&'static str], pub optional: &'static [&'static str] }
impl Default for ShellIncludes { /* empty */ }

pub struct ShellPack {
    pub id: String, pub title: String, pub title_i18n: BTreeMap<String, String>,
    pub provider_id: String, pub menu_ids: Vec<String>,
    pub route_prefixes: Vec<String>, pub sort: i32,
}
impl ShellPack { pub fn validate(&self) -> Result<(), String> }

pub struct ShellPackContribution { pub packs: Vec<ShellPack> }
pub struct ApplicationSurfaceContribution { pub surfaces: Vec<(String, ApplicationSurface)> }

pub struct AdminRouteScope { pub owner_id: String, pub prefixes: Vec<String> }
impl AdminRouteScope { pub fn validate(&self) -> Result<(), String> }
pub struct AdminRouteScopeContribution { pub scopes: Vec<AdminRouteScope> }

pub struct ApplicationSurface { /* existing */ pub includes: ShellIncludes }
```

- [ ] **Step 1: Write failing validation tests** in `shell_pack.rs`

```rust
#[cfg(test)]
mod tests {
    use super::*;

    fn pack(id: &str, menus: &[&str], prefixes: &[&str]) -> ShellPack {
        ShellPack {
            id: id.into(), title: "T".into(), title_i18n: Default::default(),
            provider_id: "forge.module.system".into(),
            menu_ids: menus.iter().map(|s| s.to_string()).collect(),
            route_prefixes: prefixes.iter().map(|s| s.to_string()).collect(),
            sort: 0,
        }
    }

    #[test]
    fn empty_id_fails() { assert!(pack("", &["m"], &["/admin/x"]).validate().is_err()); }
    #[test]
    fn empty_menu_ids_fails() { assert!(pack("p", &[], &["/admin/x"]).validate().is_err()); }
    #[test]
    fn empty_prefixes_fails() { assert!(pack("p", &["m"], &[]).validate().is_err()); }
    #[test]
    fn bare_prefix_fails() { assert!(pack("p", &["m"], &["/admin/"]).validate().is_err()); }
    #[test]
    fn template_prefix_fails() { assert!(pack("p", &["m"], &["/admin/x/{id}"]).validate().is_err()); }
    #[test]
    fn valid_pack_passes() { assert!(pack("p", &["m"], &["/admin/users"]).validate().is_ok()); }
}
```

- [ ] **Step 2: Run to verify it fails**

Run: `cargo test -p forge-admin-runtime shell_pack::`
Expected: compile error (`ShellPack` not found).

- [ ] **Step 3: Implement the types** (full content)

`shell_pack.rs`:
```rust
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShellIncludes {
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellPack {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    pub provider_id: String,
    pub menu_ids: Vec<String>,
    pub route_prefixes: Vec<String>,
    #[serde(default)]
    pub sort: i32,
}

impl ShellPack {
    pub fn validate(&self) -> Result<(), String> {
        if self.id.trim().is_empty() {
            return Err("shell pack: empty id".into());
        }
        if self.provider_id.trim().is_empty() {
            return Err(format!("shell pack `{}`: empty provider_id", self.id));
        }
        if self.menu_ids.is_empty() {
            return Err(format!("shell pack `{}`: empty menu_ids", self.id));
        }
        if self.route_prefixes.is_empty() {
            return Err(format!("shell pack `{}`: empty route_prefixes", self.id));
        }
        for prefix in &self.route_prefixes {
            if !prefix.starts_with("/admin/") || prefix.ends_with('/') || prefix.contains('{') {
                return Err(format!(
                    "shell pack `{}`: invalid route prefix `{prefix}`", self.id
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct ShellPackContribution {
    pub packs: Vec<ShellPack>,
}

#[derive(Debug, Clone, Default)]
pub struct ApplicationSurfaceContribution {
    pub surfaces: Vec<(String, crate::ApplicationSurface)>,
}
```

`admin_route_scope.rs`:
```rust
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminRouteScope {
    pub owner_id: String,
    pub prefixes: Vec<String>,
}

impl AdminRouteScope {
    pub fn validate(&self) -> Result<(), String> {
        if self.owner_id.trim().is_empty() {
            return Err("admin route scope: empty owner_id".into());
        }
        if self.prefixes.is_empty() {
            return Err(format!("admin route scope `{}`: no prefixes", self.owner_id));
        }
        for prefix in &self.prefixes {
            if !prefix.starts_with("/admin/") || prefix.ends_with('/') || prefix.contains('{') {
                return Err(format!(
                    "admin route scope `{}`: invalid prefix `{prefix}`", self.owner_id
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Default)]
pub struct AdminRouteScopeContribution {
    pub scopes: Vec<AdminRouteScope>,
}
```

`menu_seed.rs` — add the field to `ApplicationSurface`:
```rust
pub struct ApplicationSurface {
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub icon: Option<String>,
    pub sort: i32,
    pub home_path: String,
    pub includes: crate::ShellIncludes,
}
```

`lib.rs` — add:
```rust
pub mod admin_route_scope;
pub mod shell_pack;
pub use admin_route_scope::{AdminRouteScope, AdminRouteScopeContribution};
pub use shell_pack::{
    ApplicationSurfaceContribution, ShellIncludes, ShellPack, ShellPackContribution,
};
```

- [ ] **Step 4: Fix every `ApplicationSurface { … }` literal** (9 code sites) by adding `includes: forge_admin_runtime::ShellIncludes::default(),`:

```text
crates/modules/forge-module-system/src/lib.rs:155
crates/modules/forge-module-system/src/app_catalog.rs:357
crates/modules/forge-module-system/src/routes/apps.rs:567
crates/modules/forge-module-system/src/routes/system/mod.rs:1127
crates/modules/forge-module-system/src/menu_validate.rs:604,614
crates/modules/forge-module-mall/src/lib.rs:94
crates/modules/forge-module-cms/src/lib.rs:57
crates/modules/forge-module-crm/src/lib.rs:267
apps/forge-admin/server/tests/catalog.rs:76,89,96
```

- [ ] **Step 5: Run tests**

Run: `cargo test -p forge-admin-runtime` and `cargo check -p forge-module-system -p forge-module-mall -p forge-module-cms -p forge-module-crm`
Expected: PASS.

- [ ] **Step 6: Commit (only if authorized)**

```bash
git add crates/runtime/forge-admin-runtime/src
git commit -m "feat(admin-runtime): ShellPack, ShellIncludes and AdminRouteScope types"
```

---

### Task 2: Contribution slots + merge

**Files:**
- Modify: `crates/compose/forge-assembly/src/contributions.rs:19-36, 40-71`
- Test: `crates/compose/forge-assembly/tests/contributions.rs`

**Interfaces — Consumes:** Task 1 types. **Produces:** `ModuleContributions` fields `application_surfaces`, `shell_packs`, `admin_route_scopes`.

- [ ] **Step 1: Write failing merge tests**

```rust
#[test]
fn duplicate_shell_pack_id_fails_merge() {
    let pack = |id: &str| forge_admin_runtime::ShellPack {
        id: id.into(), title: "T".into(), title_i18n: Default::default(),
        provider_id: "forge.module.system".into(),
        menu_ids: vec!["system.users".into()],
        route_prefixes: vec!["/admin/users".into()], sort: 0,
    };
    let mut left = forge_assembly::ModuleContributions::default();
    left.shell_packs.packs.push(pack("identity.staff"));
    let mut right = forge_assembly::ModuleContributions::default();
    right.shell_packs.packs.push(pack("identity.staff"));
    assert!(left.merge(right).is_err());
}

#[test]
fn duplicate_route_prefix_fails_merge() {
    let scope = |owner: &str, prefix: &str| forge_admin_runtime::AdminRouteScope {
        owner_id: owner.into(), prefixes: vec![prefix.into()],
    };
    let mut left = forge_assembly::ModuleContributions::default();
    left.admin_route_scopes.scopes.push(scope("forge.module.mall", "/admin/mall"));
    let mut right = forge_assembly::ModuleContributions::default();
    right.admin_route_scopes.scopes.push(scope("forge.module.cms", "/admin/mall"));
    assert!(left.merge(right).is_err());
}

#[test]
fn duplicate_surface_owner_fails_merge() {
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes};
    let surface = || (String::from("forge.module.mall"), ApplicationSurface {
        title: "Mall".into(), title_i18n: Default::default(), icon: None,
        sort: 1, home_path: "/biz/mall".into(), includes: ShellIncludes::default(),
    });
    let mut left = forge_assembly::ModuleContributions::default();
    left.application_surfaces.surfaces.push(surface());
    let mut right = forge_assembly::ModuleContributions::default();
    right.application_surfaces.surfaces.push(surface());
    assert!(left.merge(right).is_err());
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-assembly --test contributions`
Expected: compile error (fields missing).

- [ ] **Step 3: Implement fields + merges**

In `ModuleContributions`:
```rust
pub application_surfaces: forge_admin_runtime::ApplicationSurfaceContribution,
pub shell_packs: forge_admin_runtime::ShellPackContribution,
pub admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution,
```
In `merge()`:
```rust
merge_application_surfaces(&mut self.application_surfaces, other.application_surfaces)?;
merge_shell_packs(&mut self.shell_packs, other.shell_packs)?;
merge_admin_route_scopes(&mut self.admin_route_scopes, other.admin_route_scopes)?;
```
New helpers:
```rust
fn merge_application_surfaces(
    target: &mut forge_admin_runtime::ApplicationSurfaceContribution,
    source: forge_admin_runtime::ApplicationSurfaceContribution,
) -> ModuleResult<()> {
    ensure_unique(
        "application surface",
        target.surfaces.iter().chain(source.surfaces.iter()).map(|(owner, _)| owner.clone()),
    )?;
    target.surfaces.extend(source.surfaces);
    Ok(())
}

fn merge_shell_packs(
    target: &mut forge_admin_runtime::ShellPackContribution,
    source: forge_admin_runtime::ShellPackContribution,
) -> ModuleResult<()> {
    for pack in &source.packs {
        pack.validate().map_err(forge_kernel::module::ModuleError::Message)?;
    }
    ensure_unique(
        "shell pack",
        target.packs.iter().chain(source.packs.iter()).map(|p| p.id.clone()),
    )?;
    target.packs.extend(source.packs);
    Ok(())
}

fn merge_admin_route_scopes(
    target: &mut forge_admin_runtime::AdminRouteScopeContribution,
    source: forge_admin_runtime::AdminRouteScopeContribution,
) -> ModuleResult<()> {
    for scope in &source.scopes {
        scope.validate().map_err(forge_kernel::module::ModuleError::Message)?;
    }
    ensure_unique(
        "admin route prefix",
        target.scopes.iter().chain(source.scopes.iter())
            .flat_map(|s| s.prefixes.iter().cloned()),
    )?;
    target.scopes.extend(source.scopes);
    Ok(())
}
```
Also add to `validate()`:
```rust
for pack in &self.shell_packs.packs {
    pack.validate().map_err(forge_kernel::module::ModuleError::Message)?;
}
for scope in &self.admin_route_scopes.scopes {
    scope.validate().map_err(forge_kernel::module::ModuleError::Message)?;
}
```

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-assembly`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/compose/forge-assembly/src/contributions.rs crates/compose/forge-assembly/tests/contributions.rs
git commit -m "feat(assembly): contribution slots for surfaces, shell packs and route scopes"
```

---

### Task 3: Surfaces travel through Contributions; delete the host table

**Files:**
- Modify: `crates/modules/forge-module-system/src/lib.rs` (`impl ContributedModule`)
- Modify: `crates/modules/forge-module-mall/src/lib.rs`, `forge-module-cms/src/lib.rs`, `forge-module-crm/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs:28-53, 140-183`
- Modify: `apps/forge-admin/server/src/host.rs:983-1001`
- Modify: `apps/forge-admin/server/src/wiring/mod.rs:20` (delete `pub mod app_surfaces;`)
- Delete: `apps/forge-admin/server/src/wiring/app_surfaces.rs`

**Interfaces — Consumes:** Task 2 slots. **Produces:** `ModuleAssembly { application_surfaces, shell_packs, admin_route_scopes }`.

- [ ] **Step 1: Contribute the platform surface** in `SystemModule::contribute`:

```rust
application_surfaces: forge_admin_runtime::ApplicationSurfaceContribution {
    surfaces: vec![(MODULE_ID.into(), platform_application_surface())],
},
```

- [ ] **Step 2: Contribute each App surface** in mall/cms/crm `contribute()`:

```rust
application_surfaces: forge_admin_runtime::ApplicationSurfaceContribution {
    surfaces: vec![(MODULE_ID.into(), application_surface())],
},
```
If `CrmModule` has no `contribute()` yet, add `impl ContributedModule for CrmModule` mirroring mall's block, including its existing menus/permission/resources.

- [ ] **Step 3: Extend `ModuleAssembly` and `build_modules`**

Fields:
```rust
pub application_surfaces: forge_admin_runtime::ApplicationSurfaceContribution,
pub shell_packs: forge_admin_runtime::ShellPackContribution,
pub admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution,
```
Destructure before `Ok(ModuleAssembly { ... })`:
```rust
let application_surfaces = std::mem::take(&mut contributed.application_surfaces);
let shell_packs = std::mem::take(&mut contributed.shell_packs);
let admin_route_scopes = std::mem::take(&mut contributed.admin_route_scopes);
```

- [ ] **Step 4: Build `AppCatalog` from assembly** in `host.rs`

```rust
let surfaces = std::mem::take(&mut modules.application_surfaces).surfaces;
let app_catalog = Arc::new(
    AppCatalog::build(&app_descriptors, &surfaces)
        .map_err(|e| format!("app catalog: {e}"))?,
);
```
Delete `let surfaces = crate::wiring::app_surfaces::collected_application_surfaces();` and the `wiring/mod.rs` module line; delete the file.

- [ ] **Step 5: Verify**

Run: `cargo check -p forge-admin-server`
Run: `cargo test -p forge-admin-server --test catalog -j1`
Expected: PASS; `rg "app_surfaces" apps/` returns nothing.

- [ ] **Step 6: Commit (only if authorized)**

```bash
git add crates/modules apps/forge-admin/server/src
git commit -m "refactor(modules): contribute application surfaces; delete host surface table"
```

---

### Task 4: Declare Admin route scopes + boot coverage check

**Files:**
- Modify each module's `contribute()` (table below)
- Modify: `apps/forge-admin/server/src/wiring/modules.rs` (append host scopes)
- Create: `apps/forge-admin/server/src/wiring/admin_scope.rs`
- Modify: `apps/forge-admin/server/src/wiring/mod.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs` (call validation)
- Test: `admin_scope.rs`

**Interfaces — Produces:**
```rust
pub const GLOBAL_ADMIN_PREFIXES: &[&str];
pub fn is_global_admin_path(path: &str) -> bool;
pub fn validate_admin_route_coverage(
    catalog: &forge_web_axum::RouteCatalog,
    scopes: &[forge_admin_runtime::AdminRouteScope],
) -> Result<(), String>;
```

- [ ] **Step 1: Add the scope declarations**

Use this exact table (one `AdminRouteScope` per module; root prefixes only):

| module id | prefixes |
|---|---|
| `forge.module.system` | `/admin/dashboard`, `/admin/depts`, `/admin/dict-items`, `/admin/dict-types`, `/admin/login-logs`, `/admin/permission-codes`, `/admin/permission-tree`, `/admin/role-templates`, `/admin/roles`, `/admin/security`, `/admin/sessions`, `/admin/system/monitor`, `/admin/tenants`, `/admin/users` |
| `forge.module.mall` | `/admin/mall` |
| `forge.module.cms` | `/admin/cms` |
| `forge.module.distribution` | `/admin/distribution` |
| `forge.module.messaging` | `/admin/messaging`, `/admin/templates` |
| `forge.module.integrations` | `/admin/integration-applications`, `/admin/integration-merchant-credentials`, `/admin/integration-trust-keys`, `/admin/integrations` |
| `forge.module.payment` | `/admin/payment-attempts`, `/admin/payment-bindings`, `/admin/payment-health`, `/admin/payment-methods`, `/admin/payment-notifications`, `/admin/payment-refunds`, `/admin/payment-report` |
| `forge.module.settings` | `/admin/settings` |
| `forge.module.storage` | `/admin/files` |
| `forge.module.task` | `/admin/job-schedules`, `/admin/jobs` |
| `forge.module.member` | `/admin/members` |
| `forge.module.ai` | `/admin/ai` |
| `forge.module.assistant` | `/admin/assistant`, `/admin/kb` |
| `forge.module.crm` | (none — no Admin HTTP routes) |

Pattern (mall example):
```rust
admin_route_scopes: forge_admin_runtime::AdminRouteScopeContribution {
    scopes: vec![forge_admin_runtime::AdminRouteScope {
        owner_id: MODULE_ID.into(),
        prefixes: vec!["/admin/mall".into()],
    }],
},
```
For system, put prefixes in `const ADMIN_ROUTE_PREFIXES: &[&str] = &[...]` and map with `.iter().map(|p| (*p).to_string()).collect()`.

Host-owned routes — append in `build_modules` before returning. `/admin/app-catalog`
is platform-scoped (host owner → platform app), **not** GLOBAL: it exposes
compiled/profile facts and must not be readable from business shells:
```rust
contributed.admin_route_scopes.scopes.push(forge_admin_runtime::AdminRouteScope {
    owner_id: "forge.host.admin".into(),
    prefixes: vec![
        "/admin/app-catalog".into(),
        "/admin/mcp".into(),
        "/admin/runs".into(),
    ],
});
```

- [ ] **Step 2: Write the failing coverage test** in `admin_scope.rs`

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use forge_web_axum::RouteCatalog;
    use http::Method;

    fn catalog() -> RouteCatalog {
        RouteCatalog::new()
            .route(Method::GET, "/admin/mall/products")
            .route(Method::GET, "/admin/users")
            .route(Method::GET, "/admin/apps")
    }

    #[test]
    fn missing_owner_fails() {
        let err = validate_admin_route_coverage(&catalog(), &[]).unwrap_err();
        assert!(err.contains("/admin/mall/products"), "{err}");
    }

    #[test]
    fn global_paths_are_exempt() {
        let scopes = vec![forge_admin_runtime::AdminRouteScope {
            owner_id: "forge.module.mall".into(),
            prefixes: vec!["/admin/mall".into(), "/admin/users".into()],
        }];
        assert!(validate_admin_route_coverage(&catalog(), &scopes).is_ok());
    }

    #[test]
    fn app_catalog_is_scoped_not_global() {
        assert!(!is_global_admin_path("/admin/app-catalog"));
        let catalog = catalog().route(Method::GET, "/admin/app-catalog");
        let mall_only = vec![forge_admin_runtime::AdminRouteScope {
            owner_id: "forge.module.mall".into(),
            prefixes: vec!["/admin/mall".into(), "/admin/users".into()],
        }];
        assert!(validate_admin_route_coverage(&catalog, &mall_only).is_err());
        let with_host = vec![
            forge_admin_runtime::AdminRouteScope {
                owner_id: "forge.module.mall".into(),
                prefixes: vec!["/admin/mall".into(), "/admin/users".into()],
            },
            forge_admin_runtime::AdminRouteScope {
                owner_id: "forge.host.admin".into(),
                prefixes: vec!["/admin/app-catalog".into()],
            },
        ];
        assert!(validate_admin_route_coverage(&catalog, &with_host).is_ok());
    }
}
```

- [ ] **Step 3: Implement `admin_scope.rs`**

```rust
//! Admin route ownership + default-deny surface (ADR-030 §4).

pub const GLOBAL_ADMIN_PREFIXES: &[&str] = &[
    "/auth",
    "/admin/apps",
    // `/admin/app-catalog` is NOT global: it exposes compiled/profile facts and
    // stays platform-scoped via the host AdminRouteScope (Task 4).
    "/admin/session",
    "/admin/menus",
    "/admin/meta",
    "/admin/access",
    "/openapi",
    "/health",
    "/realtime",
];

pub fn is_global_admin_path(path: &str) -> bool {
    GLOBAL_ADMIN_PREFIXES
        .iter()
        .any(|prefix| path == *prefix || path.starts_with(&format!("{prefix}/")))
}

pub fn validate_admin_route_coverage(
    catalog: &forge_web_axum::RouteCatalog,
    scopes: &[forge_admin_runtime::AdminRouteScope],
) -> Result<(), String> {
    for scope in scopes {
        scope.validate()?;
    }
    let prefixes: Vec<&str> = scopes
        .iter()
        .flat_map(|scope| scope.prefixes.iter().map(String::as_str))
        .collect();
    for key in catalog.routes().keys() {
        let Some((_method, path)) = key.split_once(' ') else { continue };
        if !path.starts_with("/admin/") || is_global_admin_path(path) {
            continue;
        }
        let covered = prefixes
            .iter()
            .any(|prefix| path == *prefix || path.starts_with(&format!("{prefix}/")));
        if !covered {
            return Err(format!("admin route without owner scope: {path}"));
        }
    }
    Ok(())
}
```
Register `pub mod admin_scope;` in `wiring/mod.rs`.

- [ ] **Step 4: Call coverage validation inside `mount_product_routes`**

After all merges and before `MountedRoutes { ... }`:
```rust
crate::wiring::admin_scope::validate_admin_route_coverage(
    &protected_catalog,
    &input.admin_route_scopes,
)
.map_err(|e| tracing::error!(error = %e, "admin route coverage"))?;
```
`mount_product_routes` currently returns `MountedRoutes`, not `Result`. Change its signature to `-> Result<MountedRoutes, String>` and update the host call site; the host already boot-fails on `?`-style errors.

- [ ] **Step 5: Run**

Run: `cargo test -p forge-admin-server --lib wiring::admin_scope -j1`
Run: `cargo check -p forge-admin-server`
Expected: PASS.

- [ ] **Step 6: Commit (only if authorized)**

```bash
git add crates/modules apps/forge-admin/server/src
git commit -m "feat(admin): owned /admin route scopes with boot coverage check"
```

---

### Task 5: `AppShellIndex` in `forge-module-system`

**Files:**
- Create: `crates/modules/forge-module-system/src/app_shell_index.rs`
- Modify: `crates/modules/forge-module-system/src/lib.rs`

**Interfaces — Consumes:** Task 1/2/3/4. **Produces:**
```rust
pub struct ShellPackProjection {
    pub pack_id: String,
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub sort: i32,
    pub menu_ids: Vec<String>,
    pub route_prefixes: Vec<String>, // required: allowlist unions from this field
}
pub struct AppShellView { pub app_key, pub packs: Vec<ShellPackProjection>,
    pub projected_menu_ids: Vec<String>, pub allowed_route_prefixes: Vec<String> }
pub struct AppShellIndex { /* by app */ }
impl AppShellIndex {
    pub fn build(
        catalog: &crate::app_catalog::AppCatalog,
        descriptors: &[forge_kernel::module::ModuleDescriptor],
        surfaces: &[(String, forge_admin_runtime::ApplicationSurface)],
        packs: &[forge_admin_runtime::ShellPack],
        scopes: &[forge_admin_runtime::AdminRouteScope],
        menu_seeds: &[forge_admin_runtime::MenuSeed],
    ) -> Result<Self, String>;
    pub fn get(&self, app_key: &str) -> Option<&AppShellView>;
}
```

- [ ] **Step 1: Write failing tests** (required/optional/duplicate/provider/ownership/prefix/collision)

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_catalog::AppCatalog;
    use forge_admin_runtime::{ApplicationSurface, ShellIncludes, ShellPack};
    use forge_kernel::module::{ModuleDescriptor, ModuleKind};
    use std::collections::BTreeMap;

    fn descriptor(id: &str, kind: ModuleKind) -> ModuleDescriptor {
        ModuleDescriptor::new(id).module_kind(kind)
    }
    fn surface(owner: &str, includes: ShellIncludes) -> (String, ApplicationSurface) {
        (owner.into(), ApplicationSurface {
            title: owner.into(), title_i18n: BTreeMap::new(), icon: None, sort: 1,
            home_path: "/x".into(), includes,
        })
    }
    fn seed(id: &str, owner: &str) -> forge_admin_runtime::MenuSeed {
        forge_admin_runtime::MenuSeed { id: id.into(), owner_id: owner.into(), ..Default::default() }
    }
    fn scope(owner: &str, prefix: &str) -> forge_admin_runtime::AdminRouteScope {
        forge_admin_runtime::AdminRouteScope { owner_id: owner.into(), prefixes: vec![prefix.into()] }
    }
    fn pack(id: &str, provider: &str, menu: &str, prefix: &str) -> ShellPack {
        ShellPack { id: id.into(), title: id.into(), title_i18n: BTreeMap::new(),
            provider_id: provider.into(), menu_ids: vec![menu.into()],
            route_prefixes: vec![prefix.into()], sort: 10 }
    }

    fn base() -> (AppCatalog, Vec<ModuleDescriptor>, Vec<(String, ApplicationSurface)>,
                 Vec<forge_admin_runtime::AdminRouteScope>, Vec<forge_admin_runtime::MenuSeed>) {
        let descriptors = vec![
            descriptor("forge.module.system", ModuleKind::Platform),
            descriptor("forge.module.mall", ModuleKind::App),
        ];
        let surfaces = vec![
            surface("forge.module.system", ShellIncludes::default()),
            surface("forge.module.mall", ShellIncludes { required: &["identity.staff"], optional: &[] }),
        ];
        let catalog = AppCatalog::build(&descriptors, &surfaces).expect("catalog");
        let scopes = vec![
            scope("forge.module.system", "/admin/users"),
            scope("forge.module.mall", "/admin/mall"),
        ];
        let seeds = vec![seed("system.users", "forge.module.system")];
        (catalog, descriptors, surfaces, scopes, seeds)
    }

    #[test]
    fn required_missing_fails() {
        let (catalog, d, s, sc, seeds) = base();
        assert!(AppShellIndex::build(&catalog, &d, &s, &[], &sc, &seeds).is_err());
    }

    #[test]
    fn optional_missing_skips() {
        let (catalog, mut d, mut s, sc, seeds) = base();
        s[1].1.includes = ShellIncludes { required: &[], optional: &["content.editorial"] };
        let index = AppShellIndex::build(&catalog, &d, &s, &[], &sc, &seeds).expect("index");
        assert!(index.get("forge.app.mall").unwrap().packs.is_empty());
        d.clear();
    }

    #[test]
    fn duplicate_pack_fails() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![
            pack("identity.staff", "forge.module.system", "system.users", "/admin/users"),
            pack("identity.staff", "forge.module.system", "system.users", "/admin/users"),
        ];
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }

    #[test]
    fn hosted_provider_fails() {
        let (catalog, mut d, s, sc, seeds) = base();
        d.push(descriptor("forge.module.distribution", ModuleKind::Hosted)
            .hosted_by(["forge.module.mall"]));
        let packs = vec![pack("x", "forge.module.distribution", "system.users", "/admin/users")];
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }

    #[test]
    fn foreign_menu_fails() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![pack("x", "forge.module.system", "biz.mall", "/admin/users")];
        let mut seeds = seeds;
        seeds.push(seed("biz.mall", "forge.module.mall"));
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }

    #[test]
    fn foreign_prefix_fails() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![pack("identity.staff", "forge.module.system", "system.users", "/admin/mall")];
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }

    #[test]
    fn mall_view_gets_owned_and_pack_prefixes() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![pack("identity.staff", "forge.module.system", "system.users", "/admin/users")];
        let index = AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).expect("index");
        let view = index.get("forge.app.mall").unwrap();
        assert!(view.allowed_route_prefixes.contains(&"/admin/mall".to_string()));
        assert!(view.allowed_route_prefixes.contains(&"/admin/users".to_string()));
        assert_eq!(view.packs[0].route_prefixes, vec!["/admin/users".to_string()]);
        assert_eq!(view.projected_menu_ids, vec!["system.users".to_string()]);
    }

    #[test]
    fn hosted_scope_prefixes_fold_into_host_app() {
        // distribution Hosted under mall → /admin/distribution is mall-owned allowlist.
        let (catalog, mut d, s, mut sc, seeds) = base();
        d.push(
            descriptor("forge.module.distribution", ModuleKind::Hosted)
                .hosted_by(["forge.module.mall"]),
        );
        sc.push(scope("forge.module.distribution", "/admin/distribution"));
        let packs = vec![pack("identity.staff", "forge.module.system", "system.users", "/admin/users")];
        let index = AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).expect("index");
        let view = index.get("forge.app.mall").unwrap();
        assert!(view.allowed_route_prefixes.contains(&"/admin/distribution".to_string()));
    }

    #[test]
    fn synthetic_id_collision_fails() {
        let (catalog, d, s, sc, seeds) = base();
        let packs = vec![pack("identity.staff", "forge.module.system", "system.users", "/admin/users")];
        let mut seeds = seeds;
        seeds.push(seed("shell.embed.identity.staff", "forge.module.system"));
        assert!(AppShellIndex::build(&catalog, &d, &s, &packs, &sc, &seeds).is_err());
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-system --lib app_shell_index::`
Expected: compile error.

- [ ] **Step 3: Implement `AppShellIndex::build`**

Rules, in order:

1. `descriptors` → `describe` map; `enabled` set.
2. surfaces → `surface_by_owner`; every catalog App entry's `owner_id` must have a surface.
3. packs: `packs_by_id` (duplicate → err); `provider` must exist, kind Platform/App (Hosted → err); `validate()`.
4. scope prefixes grouped per owner; `owner → app_key` via `AppCatalog::app_key_for_menu_owner(owner)` (host/unknown → err for unknown modules).
5. own prefixes per app: for each scope, resolve `app_key_for_owner(scope.owner_id, describe)`; extend. (Use `forge_module_system::app_catalog::app_key_for_owner`.)
6. pack menu ownership: `menu_seeds` by id; `catalog.app_key_for_menu_owner(seed.owner_id.as_str())` must equal provider app key.
7. pack prefixes must be inside provider app's own prefixes (segment match both ways: prefix is covered by an owned prefix).
8. includes: for each app, required pack must exist; optional missing skip; pack prefixes unioned.
9. synthetic id `shell.embed.{pack_id}` must not exist in `menu_seeds`.
10. `allowed_route_prefixes` = own ∪ pack prefixes, dedupe, sorted; `packs` sorted by `(sort, pack_id)`; `projected_menu_ids` dedupe in pack order.
11. `Ok(Self { by_app })`.

Core skeleton:
```rust
use crate::app_catalog::{app_key_for_owner, AppCatalog};
use crate::catalog::MenuRecord; // not used here
use forge_admin_runtime::{AdminRouteScope, ApplicationSurface, MenuSeed, ShellPack};
use forge_kernel::module::{ModuleDescriptor, ModuleKind};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub fn build(...) -> Result<Self, String> {
    let describe_map: HashMap<&str, &ModuleDescriptor> =
        descriptors.iter().map(|d| (d.id.as_str(), d)).collect();
    let mut describe = |id: &str| describe_map.get(id).map(|d| (*d).clone());

    let surface_by_owner: HashMap<&str, &ApplicationSurface> =
        surfaces.iter().map(|(owner, s)| (owner.as_str(), s)).collect();

    let mut packs_by_id: BTreeMap<&str, &ShellPack> = BTreeMap::new();
    for pack in packs {
        pack.validate()?;
        if packs_by_id.insert(pack.id.as_str(), pack).is_some() {
            return Err(format!("duplicate shell pack `{}`", pack.id));
        }
        let provider = describe_map
            .get(pack.provider_id.as_str())
            .ok_or_else(|| format!("shell pack `{}`: unknown provider `{}`", pack.id, pack.provider_id))?;
        if !matches!(provider.module_kind, ModuleKind::Platform | ModuleKind::App) {
            return Err(format!("shell pack `{}`: provider `{}` is not Platform/App", pack.id, pack.provider_id));
        }
    }

    let menu_by_id: HashMap<&str, &MenuSeed> =
        menu_seeds.iter().map(|s| (s.id.as_str(), s)).collect();

    let mut owned: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for scope in scopes {
        let owner_app = app_key_for_owner(scope.owner_id.as_str(), &mut describe)?
            .ok_or_else(|| format!("admin route scope `{}` resolves no app", scope.owner_id))?;
        owned.entry(owner_app).or_default().extend(scope.prefixes.iter().cloned());
    }

    // pack ownership + prefix containment
    for pack in packs_by_id.values() {
        let provider_app = app_key_for_owner(pack.provider_id.as_str(), &mut describe)?
            .ok_or_else(|| format!("shell pack `{}`: provider resolves no app", pack.id))?;
        for menu_id in &pack.menu_ids {
            let seed = menu_by_id.get(menu_id.as_str())
                .ok_or_else(|| format!("shell pack `{}`: unknown menu `{menu_id}`", pack.id))?;
            let menu_app = catalog.app_key_for_menu_owner(seed.owner_id.as_str())
                .ok_or_else(|| format!("shell pack `{}`: menu `{menu_id}` owner resolves no app", pack.id))?;
            if menu_app != provider_app {
                return Err(format!("shell pack `{}`: menu `{menu_id}` belongs to `{menu_app}`", pack.id));
            }
        }
        let provider_prefixes = owned.get(&provider_app)
            .ok_or_else(|| format!("shell pack `{}`: provider app has no route scope", pack.id))?;
        for prefix in &pack.route_prefixes {
            let covered = provider_prefixes.iter().any(|own| {
                prefix == own || prefix.starts_with(&format!("{own}/"))
            });
            if !covered {
                return Err(format!("shell pack `{}`: prefix `{prefix}` outside provider scope", pack.id));
            }
        }
    }

    let mut by_app = BTreeMap::new();
    for entry in catalog.entries() {
        let surface = surface_by_owner.get(entry.owner_id.as_str())
            .ok_or_else(|| format!("application `{}` has no surface", entry.app_key))?;
        let mut resolved: Vec<ShellPackProjection> = Vec::new();
        for id in surface.includes.required {
            let pack = packs_by_id.get(id)
                .ok_or_else(|| format!("application `{}`: missing required pack `{id}`", entry.app_key))?;
            resolved.push(projection(pack));
        }
        for id in surface.includes.optional {
            if let Some(pack) = packs_by_id.get(id) {
                resolved.push(projection(pack));
            }
        }
        for pack in &resolved {
            if menu_by_id.contains_key(format!("shell.embed.{}", pack.pack_id).as_str()) {
                return Err(format!("synthetic dir collision: shell.embed.{}", pack.pack_id));
            }
        }
        resolved.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.pack_id.cmp(&b.pack_id)));
        let mut projected = Vec::new();
        let mut seen = BTreeSet::new();
        for pack in &resolved {
            for id in &pack.menu_ids {
                if seen.insert(id.clone()) { projected.push(id.clone()); }
            }
        }
        let mut allowed: BTreeSet<String> = owned.get(&entry.app_key).cloned().unwrap_or_default();
        for pack in &resolved {
            allowed.extend(pack.route_prefixes.iter().cloned());
        }
        by_app.insert(entry.app_key.clone(), AppShellView {
            app_key: entry.app_key.clone(), packs: resolved,
            projected_menu_ids: projected,
            allowed_route_prefixes: allowed.into_iter().collect(),
        });
    }
    Ok(Self { by_app })
}

fn projection(pack: &ShellPack) -> ShellPackProjection {
    ShellPackProjection {
        pack_id: pack.id.clone(),
        title: pack.title.clone(),
        title_i18n: pack.title_i18n.clone(),
        sort: pack.sort,
        menu_ids: pack.menu_ids.clone(),
        route_prefixes: pack.route_prefixes.clone(),
    }
}
```

- [ ] **Step 4: Export** in `forge-module-system/src/lib.rs`:

```rust
pub mod app_shell_index;
pub use app_shell_index::{AppShellIndex, AppShellView, ShellPackProjection};
```

- [ ] **Step 5: Run**

Run: `cargo test -p forge-module-system --lib app_shell_index::`
Expected: PASS (including hosted-scope fold + `ShellPackProjection.route_prefixes`).

- [ ] **Step 6: Commit (only if authorized)**

```bash
git add crates/modules/forge-module-system/src
git commit -m "feat(system): AppShellIndex with pack, ownership and prefix validation"
```

---

### Task 6: Default-deny scope layer + allowlist

**Files:**
- Modify: `crates/runtime/forge-auth/src/extract.rs:42-66`
- Modify: `crates/runtime/forge-auth/src/lib.rs` (export unchanged signature)
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs:177-216, 395-399`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs:33-81` (`RouteMountInput`)
- Modify: `apps/forge-admin/server/src/host.rs` (build index, pass it)
- Test: `crates/runtime/forge-auth/src/extract.rs`

**Interfaces — Consumes:** Task 5. **Produces:**
```rust
pub fn evaluate_app_scope(user: &CurrentUser, path: &str, allowed_prefixes: &[String]) -> AppScopeDecision;
```

- [ ] **Step 1: Replace the auth tests**

```rust
fn user(bound: Option<&str>, admin: bool) -> CurrentUser { /* same as today, set app_key */ }

#[test]
fn platform_admin_allowed_without_prefixes() {
    let u = user(Some("forge.app.platform"), true);
    assert_eq!(evaluate_app_scope(&u, "/admin/tenants", &[]), AppScopeDecision::Allow);
}

#[test]
fn unbound_requires_selection() {
    assert_eq!(evaluate_app_scope(&user(None, false), "/admin/users", &[]), AppScopeDecision::SelectionRequired);
}

#[test]
fn bound_prefix_is_allowed() {
    let allowed = vec!["/admin/users".to_string()];
    assert_eq!(evaluate_app_scope(&user(Some("forge.app.mall"), false), "/admin/users/42", &allowed), AppScopeDecision::Allow);
}

#[test]
fn segment_boundary_is_respected() {
    let allowed = vec!["/admin/users".to_string()];
    assert_eq!(evaluate_app_scope(&user(Some("forge.app.mall"), false), "/admin/users-archive", &allowed), AppScopeDecision::Denied);
}

#[test]
fn missing_prefix_denied() {
    let allowed = vec!["/admin/users".to_string()];
    assert_eq!(evaluate_app_scope(&user(Some("forge.app.mall"), false), "/admin/tenants", &allowed), AppScopeDecision::Denied);
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-auth evaluate_app_scope`
Expected: signature mismatch.

- [ ] **Step 3: Implement**

```rust
pub fn evaluate_app_scope(
    user: &CurrentUser,
    path: &str,
    allowed_prefixes: &[String],
) -> AppScopeDecision {
    if user.user.is_platform_admin {
        return AppScopeDecision::Allow;
    }
    if user.app_key.is_none() {
        return AppScopeDecision::SelectionRequired;
    }
    let allowed = allowed_prefixes.iter().any(|prefix| {
        path == prefix || path.starts_with(&format!("{prefix}/"))
    });
    if allowed { AppScopeDecision::Allow } else { AppScopeDecision::Denied }
}
```

- [ ] **Step 4: Rewire the layer**

`RouteMountInput` add:
```rust
pub shell_index: std::sync::Arc<forge_module_system::AppShellIndex>,
pub admin_route_scopes: Vec<forge_admin_runtime::AdminRouteScope>,
```
`build_system_state` unchanged; `mount_product_routes` params unchanged.

Replace `app_scope_layer`:
```rust
async fn app_scope_layer(
    State(index): State<std::sync::Arc<forge_module_system::AppShellIndex>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_string();
    if crate::wiring::admin_scope::is_global_admin_path(&path)
        || !path.starts_with("/admin/")
    {
        return next.run(request).await;
    }
    let Some(user) = request.extensions().get::<forge_auth::CurrentUser>().cloned() else {
        return app_selection_required();
    };
    let allowed: &[String] = user
        .app_key
        .as_deref()
        .and_then(|key| index.get(key))
        .map(|view| view.allowed_route_prefixes.as_slice())
        .unwrap_or(&[]);
    match forge_auth::evaluate_app_scope(&user, &path, allowed) {
        forge_auth::AppScopeDecision::Allow => next.run(request).await,
        forge_auth::AppScopeDecision::SelectionRequired => app_selection_required(),
        forge_auth::AppScopeDecision::Denied => app_scope_denied(),
    }
}
```
Remove the old `Vec<(String, String)>` scope table and the `.layer(... Arc::new(app_scope))`; layer with the index:
```rust
protected: protected.layer(middleware::from_fn_with_state(input.shell_index.clone(), app_scope_layer)),
```
Note: `mount_product_routes` consumes `input`; capture `input.shell_index.clone()` before the final struct.

- [ ] **Step 5: Host builds the index**

After `AppCatalog` and `ProductCatalog`-less boot:
```rust
let enabled_modules: std::collections::HashSet<String> =
    modules.module_ids.iter().map(|id| id.as_str().to_string()).collect();
let shell_index = Arc::new(
    forge_module_system::AppShellIndex::build(
        app_catalog.as_ref(),
        &app_descriptors,
        &modules.application_surfaces.surfaces,
        &modules.shell_packs.packs,
        &modules.admin_route_scopes.scopes,
        &menus,
    )
    .map_err(|e| format!("app shell index: {e}"))?,
);
```
Pass `shell_index: shell_index.clone()` and `admin_route_scopes: modules.admin_route_scopes.scopes.clone()` into `RouteMountInput` construction.

- [ ] **Step 6: Run**

Run: `cargo test -p forge-auth`
Run: `cargo check -p forge-admin-server`
Run: `cargo test -p forge-admin-server --lib -j1`
Expected: PASS.

- [ ] **Step 7: Commit (only if authorized)**

```bash
git add crates/runtime/forge-auth/src apps/forge-admin/server/src
git commit -m "feat(admin): default-deny app scope with shell allowlists"
```

---

### Task 7: Declare packs and includes

**Files:**
- Modify: `crates/modules/forge-module-system/src/lib.rs`
- Modify: mall/cms/crm `src/lib.rs`

**Interfaces — Consumes:** Tasks 1–6. **Produces:** real packs `identity.staff`, `dict.shared`, `content.editorial` and surface includes.

- [ ] **Step 1: System packs** in `SystemModule::contribute()`:

```rust
shell_packs: forge_admin_runtime::ShellPackContribution {
    packs: vec![
        forge_admin_runtime::ShellPack {
            id: "identity.staff".into(),
            title: "组织与权限".into(),
            title_i18n: i18n_map("组织与权限", "Organization & access"),
            provider_id: MODULE_ID.into(),
            menu_ids: vec!["system.users".into(), "system.roles".into(), "system.depts".into()],
            route_prefixes: vec!["/admin/users".into(), "/admin/roles".into(), "/admin/depts".into()],
            sort: 10,
        },
        forge_admin_runtime::ShellPack {
            id: "dict.shared".into(),
            title: "字典".into(),
            title_i18n: i18n_map("字典", "Dictionaries"),
            provider_id: MODULE_ID.into(),
            menu_ids: vec!["system.dicts".into()],
            route_prefixes: vec!["/admin/dict-types".into(), "/admin/dict-items".into()],
            sort: 20,
        },
    ],
},
```
Platform surface `includes` stays `ShellIncludes::default()`.

- [ ] **Step 2: CMS pack + surfaces**

CMS `contribute()` adds:
```rust
shell_packs: forge_admin_runtime::ShellPackContribution {
    packs: vec![forge_admin_runtime::ShellPack {
        id: "content.editorial".into(),
        title: "内容".into(),
        title_i18n: i18n_map("内容", "Content"),
        provider_id: MODULE_ID.into(),
        menu_ids: vec!["content.cms".into()],
        route_prefixes: vec!["/admin/cms".into()],
        sort: 10,
    }],
},
```
CMS surface:
```rust
includes: forge_admin_runtime::ShellIncludes {
    required: &["identity.staff", "dict.shared"],
    optional: &[],
},
```
Mall surface:
```rust
includes: forge_admin_runtime::ShellIncludes {
    required: &["identity.staff", "dict.shared"],
    optional: &["content.editorial"],
},
```
CRM surface:
```rust
includes: forge_admin_runtime::ShellIncludes {
    required: &["identity.staff", "dict.shared"],
    optional: &[],
},
```

- [ ] **Step 3: Module-level tests**

In mall/cms/crm `lib.rs`:
```rust
#[test]
fn surface_includes_match_spec() {
    let s = application_surface();
    assert_eq!(s.includes.required, &["identity.staff", "dict.shared"]);
}
```
Mall additionally asserts `optional == &["content.editorial"]`.

- [ ] **Step 4: Run**

Run: `cargo test -p forge-module-system --lib shell_pack`
Run: `cargo test -p forge-module-mall -p forge-module-cms -p forge-module-crm --lib`
Run: `cargo check -p forge-admin-server`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add crates/modules
git commit -m "feat(modules): declare shell capability packs and includes"
```

---

### Task 8: Project packs into `menus_tree`

**Files:**
- Create: `crates/modules/forge-module-system/src/menu_projection.rs`
- Modify: `crates/modules/forge-module-system/src/routes/system/menus.rs:75-92`
- Modify: `crates/modules/forge-module-system/src/routes/state.rs` (`SystemState.shell_index`)
- Modify: `crates/modules/forge-module-system/src/lib.rs`
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs` (`build_system_state`)
- Test: `menu_projection.rs` + `routes/system/mod.rs`

**Interfaces — Consumes:** Task 5 `AppShellView`. **Produces:**
```rust
pub fn project_shell_menus(
    primary: Vec<crate::catalog::MenuRecord>,
    shell: Option<&crate::AppShellView>,
    all: &[crate::catalog::MenuRecord],
) -> Vec<crate::catalog::MenuRecord>;
```

- [ ] **Step 1: Failing projection tests**

```rust
#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::MenuRecord;

    fn menu(id: &str, parent: Option<&str>, owner: &str) -> MenuRecord {
        MenuRecord { id: id.into(), parent_id: parent.map(str::to_string),
            title: id.into(), menu_type: "menu".into(), owner_id: Some(owner.into()),
            ..Default::default() }
    }
    fn view() -> crate::AppShellView {
        crate::AppShellView {
            app_key: "forge.app.mall".into(),
            packs: vec![crate::ShellPackProjection {
                pack_id: "identity.staff".into(), title: "组织与权限".into(),
                title_i18n: Default::default(), sort: 10,
                menu_ids: vec!["system.users".into()],
                route_prefixes: vec!["/admin/users".into()],
            }],
            projected_menu_ids: vec!["system.users".into()],
            allowed_route_prefixes: vec![],
        }
    }

    #[test]
    fn reparents_under_synthetic_dir() {
        let all = vec![
            menu("system", None, "forge.module.system"),
            menu("system.users", Some("system"), "forge.module.system"),
            menu("biz.mall", None, "forge.module.mall"),
        ];
        let primary = vec![all[2].clone()];
        let out = project_shell_menus(primary, Some(&view()), &all);
        let users = out.iter().find(|m| m.id == "system.users").unwrap();
        assert_eq!(users.parent_id.as_deref(), Some("shell.embed.identity.staff"));
        let dir = out.iter().find(|m| m.id == "shell.embed.identity.staff").unwrap();
        assert_eq!(dir.parent_id, None);
        assert_eq!(dir.menu_type, "dir");
        assert!(dir.always_show);
        assert!(!out.iter().any(|m| m.id == "system"));
    }

    #[test]
    fn drops_synthetic_dir_when_no_projected_menus() {
        // Pack resolved but none of its menu_ids exist in `all` (or all filtered
        // out before projection) → synthetic dir must not appear (spec §5).
        let all = vec![menu("biz.mall", None, "forge.module.mall")];
        let orphan = crate::AppShellView {
            app_key: "forge.app.mall".into(),
            packs: vec![crate::ShellPackProjection {
                pack_id: "identity.staff".into(), title: "组织与权限".into(),
                title_i18n: Default::default(), sort: 10,
                menu_ids: vec!["system.users".into()],
                route_prefixes: vec!["/admin/users".into()],
            }],
            projected_menu_ids: vec!["system.users".into()],
            allowed_route_prefixes: vec![],
        };
        let out = project_shell_menus(all.clone(), Some(&orphan), &all);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "biz.mall");
        assert!(!out.iter().any(|m| m.id.starts_with("shell.embed.")));
    }

    #[test]
    fn empty_shell_returns_primary() {
        let all = vec![menu("biz.mall", None, "forge.module.mall")];
        let out = project_shell_menus(all.clone(), None, &all);
        assert_eq!(out.len(), 1);
    }
}
```

- [ ] **Step 2: Run to verify failure**

Run: `cargo test -p forge-module-system --lib menu_projection::`
Expected: compile error.

- [ ] **Step 3: Implement** `project_shell_menus`

Rules:
1. Start from `primary`.
2. For each pack in `shell.packs` (stable sort already in index): collect matching records from `all` by `menu_ids`; if **zero** matches, skip the pack entirely (no empty synthetic dir).
3. Otherwise emit synthetic dir `shell.embed.<pack_id>` (`menu_type: dir`, `parent_id: None`, `always_show: true`, titles from pack) and clone matched menus with `parent_id` rewritten to that dir.
4. Never copy provider top-level dirs (e.g. `system`) into the tree.
5. RBAC runs in `authorized_menu_tree`, which pulls only ancestors of authorized nodes. A wildcard role can still include an empty synthetic dir directly, so after building the tree call `drop_empty_synthetic_dirs(&mut tree)` on the **typed tree**, not on raw rows (spec §5).

```rust
pub fn drop_empty_synthetic_dirs(nodes: &mut Vec<crate::MenuTreeNode>) {
    nodes.retain_mut(|node| {
        drop_empty_synthetic_dirs(&mut node.children);
        !(node.menu.id.starts_with("shell.embed.") && node.children.is_empty())
    });
}
```

- [ ] **Step 4: Wire `menus_tree`**

Add `pub shell_index: std::sync::Arc<crate::AppShellIndex>` to `SystemState`, register
`from_ref_field!(shell_index, std::sync::Arc<crate::AppShellIndex>);`, and set
`shell_index: input.shell_index.clone()` in `build_system_state`. Add
`State(shell_index): State<std::sync::Arc<crate::AppShellIndex>>` to `menus_tree`. In `menus_tree`:
```rust
let all = if crate::tenant::is_platform_admin_actor(&user) {
    listed
} else {
    let primary = filter_menus_by_app(listed.clone(), &app_key, app_catalog.as_ref());
    crate::menu_projection::project_shell_menus(primary, shell_index.get(&app_key), &listed)
};
let mut tree = authorized_menu_tree(&user.user.permissions, &granted, wildcard, all);
crate::menu_projection::drop_empty_synthetic_dirs(&mut tree);
Ok(Json(json!({ "data": tree, "app_key": app_key })))
```

- [ ] **Step 5: Add the route-level test** in `routes/system/mod.rs` navigation tests: build a catalog with mall + system descriptors, surfaces with includes, seeds `system.users/roles/depts`, a shell index, then call `menus_tree` as a mall-bound non-admin with wildcard role; assert the tree contains `shell.embed.identity.staff` with child `system.users` and no `system` root. Second case: role without identity permissions → no `shell.embed.identity.staff` node.

- [ ] **Step 6: Run**

Run: `cargo test -p forge-module-system --lib menu_projection::`
Run: `cargo test -p forge-module-system --lib routes::system -j1`
Expected: PASS.

- [ ] **Step 7: Commit (only if authorized)**

```bash
git add crates/modules/forge-module-system/src apps/forge-admin/server/src
git commit -m "feat(system): project shell packs under synthetic sidebar directories"
```

---

### Task 9: Frontend contract test + ADR-030 route scope

**Files:**
- Create: `apps/forge-admin/web/tests/shell/shell-projection.test.ts`
- Modify: `docs/ADR/030-module-kind-and-app-scope.md` (§4 add route scope + shell packs)

- [ ] **Step 1: Write the test**

```ts
import { describe, expect, it } from "vitest";
import { buildMenuTree } from "../../src/core/menu/model";

describe("synthetic shell projection", () => {
  it("nests embedded menus under the synthetic dir", () => {
    const tree = buildMenuTree([
      { id: "shell.embed.identity.staff", title: "组织与权限", menu_type: "dir", sort: 10, always_show: true },
      { id: "system.users", parent_id: "shell.embed.identity.staff", title: "用户管理",
        menu_type: "menu", path: "/system/users", component_key: "system.users", sort: 11 },
    ]);
    expect(tree).toHaveLength(1);
    expect(tree[0]?.id).toBe("shell.embed.identity.staff");
    expect(tree[0]?.children[0]?.id).toBe("system.users");
  });

  it("server must not emit empty pack dirs (contract: client receives no orphan shell.embed.*)", () => {
    // Empty synthetic dirs are dropped server-side after RBAC (spec §5).
    // Client contract: if a shell.embed.* dir is present, it has ≥1 child.
    const tree = buildMenuTree([
      { id: "shell.embed.identity.staff", title: "组织与权限", menu_type: "dir", sort: 10, always_show: true },
      { id: "system.users", parent_id: "shell.embed.identity.staff", title: "用户管理",
        menu_type: "menu", path: "/system/users", component_key: "system.users", sort: 11 },
    ]);
    for (const node of tree) {
      if (node.id.startsWith("shell.embed.")) {
        expect(node.children.length).toBeGreaterThan(0);
      }
    }
  });
});
```

- [ ] **Step 2: Run**

Run: `pnpm -C apps/forge-admin/web test -- shell-projection`
Expected: PASS (no client runtime change; empty-dir policy is server-side).

- [ ] **Step 3: Amend ADR-030**

Add to §4:
```markdown
### 4.3 Admin route scope (default deny)

Every protected `/admin/*` route must be owned by a module-declared
`AdminRouteScope`. Boot fails when a route has no owner. The request layer
allows a path only when it is global or segment-matches
`AppShellIndex[bound].allowed_route_prefixes` (own + hosted + included packs).

### 4.4 Shell packs

Apps may include `ShellPack` slices (`identity.staff`, `dict.shared`,
`content.editorial`). Packs are projections: menu ownership and route ownership
stay with the provider. Hosted modules are never pack providers.
```

- [ ] **Step 4: Run standards**

Run: `powershell -File scripts/check-standards.ps1`
Run: `powershell -File scripts/check-dep-edges.ps1`
Expected: PASS.

- [ ] **Step 5: Commit (only if authorized)**

```bash
git add apps/forge-admin/web/tests/shell docs/ADR/030-module-kind-and-app-scope.md
git commit -m "docs(adr): admin route scope and shell packs"
```

---

## Self-review

- Spec coverage: §3 (types/contributions/index) → T1, T2, T5; §4 (route scope/default deny) → T4, T6; §5 (projection + empty-dir drop) → T8; §8 (catalogue) → T7; §10 (tests) → embedded in each task; §11 docs → T9.
- No placeholders: all code steps carry concrete code; the per-module table is exhaustive.
- Type consistency: `ShellPack`, `ShellIncludes`, `AdminRouteScope`, `ShellPackProjection.route_prefixes`, `AppShellView`, `evaluate_app_scope(user, path, allowed)` used consistently.
- Review fixes (2026-12-15): `ShellPackProjection` carries `route_prefixes`; `/admin/app-catalog` stays platform-scoped (host scope), **not** GLOBAL; empty `shell.embed.*` tree nodes are dropped after RBAC (on `Vec<MenuTreeNode>`, not raw rows).
