# Platform-admin console nav Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Super-admins skip the app picker, see every role-visible menu, and bypass Admin route `app_scope`; normal multi-app users keep picker + per-app sidebar.

**Architecture:** Early-exit in `resolve_login_app_binding` for `is_platform_admin` (bind `forge.app.platform`, never `selection_required`). Skip `filter_menus_by_app` in `menus_tree` for platform-admin actors. Short-circuit `app_scope_layer` when `CurrentUser.user.is_platform_admin`. Fix the frontend login redirect that treated `applications.length > 1` as selection required. Amend ADR-030 / UPGRADING.

**Tech Stack:** Rust (`forge-module-system`, `forge-admin-server`), Axum extractors, React auth provider (`forge-admin-web`), vitest / cargo test.

## Global Constraints

- Spec: `docs/superpowers/specs/2026-12-15-platform-admin-console-nav-design.md` (authoritative).
- Do not change ModuleKind, ApplicationSurface, flat-menu ownership, or `validate_menu_app_domain`.
- Do not union business menu seeds into platform owner; exemption is read-path only.
- Predicate: `user.is_platform_admin` / `is_platform_admin_actor` only (no new permission code).
- Ordinary users: multi-app picker + `filter_menus_by_app` + `app_scope` unchanged; `multi_app=false` + multiple business grants still fails.
- Prefer `-j1` for large `forge-admin-server` test bins if the host pagefile OOMs.

## File map

| File | Responsibility |
|---|---|
| `crates/modules/forge-module-system/src/routes/apps.rs` | Login binding early-exit + unit tests |
| `crates/modules/forge-module-system/src/routes/system/menus.rs` | Skip app filter for platform admin |
| `crates/modules/forge-module-system/src/routes/system/mod.rs` | menus_tree tests for platform admin |
| `apps/forge-admin/server/src/wiring/route_mount.rs` | `app_scope_layer` bypass |
| `apps/forge-admin/web/src/runtime/auth/auth-provider.tsx` | Login navigate uses only `app_selection_required` |
| `apps/forge-admin/web/src/core/auth/post-login-nav.ts` (new) | Pure helper + vitest target |
| `docs/ADR/030-module-kind-and-app-scope.md` | Operator exception |
| `docs/UPGRADING.md` | Short upgrade note |

---

### Task 1: Platform-admin login binds platform without picker

**Files:**
- Modify: `crates/modules/forge-module-system/src/routes/apps.rs` (`resolve_login_app_binding`, tests module)
- Test: same file `#[cfg(test)]`

**Interfaces:**
- Consumes: `is_platform_admin(&UserAccount)`, `PLATFORM_APP_KEY`, `AppCatalog::granted_entries`, existing `AppBinding`
- Produces: For platform admin + `TenantBinding::Tenant`: `app_key = Some(PLATFORM_APP_KEY)`, `selection_required = false`, `applications` = summaries of all granted catalog entries (implicitly all enabled apps)

- [ ] **Step 1: Write the failing test**

Add after `platform_admin_implicitly_holds_every_app` in `apps.rs` tests:

```rust
#[tokio::test]
async fn platform_admin_binds_platform_without_picker() {
    let memory = MemoryCatalog::new();
    let apps = catalog();
    // No explicit grants — platform admin still holds every catalog app.
    let binding = resolve_login_app_binding(
        &memory,
        &apps,
        &MemoryAppAccessPolicy(true),
        &account("admin", true),
        &TenantBinding::tenant("default"),
    )
    .await
    .expect("binding");
    assert_eq!(binding.app_key.as_deref(), Some(crate::app_catalog::PLATFORM_APP_KEY));
    assert!(!binding.selection_required);
    assert_eq!(binding.applications.len(), 2);
    assert!(binding
        .applications
        .iter()
        .any(|row| row["app_key"] == "forge.app.mall"));
}

#[tokio::test]
async fn platform_admin_ignores_multi_app_disabled_multiple_business() {
    let memory = MemoryCatalog::new();
    let descriptors = vec![
        ModuleDescriptor::new("forge.module.system").module_kind(ModuleKind::Platform),
        ModuleDescriptor::new("forge.module.mall").module_kind(ModuleKind::App),
        ModuleDescriptor::new("forge.module.cms").module_kind(ModuleKind::App),
    ];
    let surfaces = vec![
        (
            "forge.module.system".into(),
            surface("platform", "/dashboard", 1),
        ),
        ("forge.module.mall".into(), surface("mall", "/biz/mall", 2)),
        ("forge.module.cms".into(), surface("cms", "/content/cms", 3)),
    ];
    let apps = AppCatalog::build(&descriptors, &surfaces).expect("catalog");
    let binding = resolve_login_app_binding(
        &memory,
        &apps,
        &SingleAppPolicy,
        &account("admin", true),
        &TenantBinding::tenant("default"),
    )
    .await
    .expect("platform admin must not hit multi_app_disabled_multiple_grants");
    assert_eq!(binding.app_key.as_deref(), Some(crate::app_catalog::PLATFORM_APP_KEY));
    assert!(!binding.selection_required);
}
```

- [ ] **Step 2: Run tests to verify they fail**

Run: `cargo test -p forge-module-system --lib routes::apps::tests::platform_admin_binds_platform_without_picker routes::apps::tests::platform_admin_ignores_multi_app_disabled_multiple_business -- --nocapture`

Expected: FAIL — current code either sets `selection_required` (multi_app true) or returns `multi_app_disabled_multiple_grants` (multi_app false).

- [ ] **Step 3: Implement early-exit in `resolve_login_app_binding`**

After computing `granted` / empty check and `entries`, before the `multi_app` branch:

```rust
if is_platform_admin(user) {
    let platform_key = crate::app_catalog::PLATFORM_APP_KEY;
    if !apps.contains(platform_key) {
        return Err(WebError::Internal(
            "platform application missing from catalog".into(),
        ));
    }
    return Ok(AppBinding {
        app_key: Some(platform_key.to_string()),
        applications: summaries(&entries),
        selection_required: false,
    });
}
```

Keep `TenantBinding::Global` early-return unchanged (still no business app_key).

- [ ] **Step 4: Run tests to verify they pass**

Run: `cargo test -p forge-module-system --lib routes::apps::tests::platform_admin_ -- --nocapture`

Expected: PASS (including `platform_admin_implicitly_holds_every_app`).

Also re-run: `cargo test -p forge-module-system --lib routes::apps::tests:: -- --nocapture`  
Expected: all existing apps route tests PASS.

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-system/src/routes/apps.rs
git commit -m "fix(system): bind platform admin to platform app without picker"
```

---

### Task 2: Platform-admin menu tree skips app filter

**Files:**
- Modify: `crates/modules/forge-module-system/src/routes/system/menus.rs` (`menus_tree`)
- Modify: `crates/modules/forge-module-system/src/routes/system/mod.rs` (tests)
- Test: `routes::system::role_route_tests` in `mod.rs`

**Interfaces:**
- Consumes: `is_platform_admin_actor`, `filter_menus_by_app`, existing `resolve_menu_app`
- Produces: Platform-admin actors receive unfiltered `list_menus()` into `authorized_menu_tree`; others still filtered by bound app

- [ ] **Step 1: Write the failing test**

In `mod.rs` test module (near other `menus_tree_*` tests), add:

```rust
#[tokio::test]
async fn menus_tree_platform_admin_sees_all_apps() {
    let catalog: SharedCatalog = MemoryCatalog::shared();
    catalog
        .save_menu(MenuRecord {
            id: "dashboard".into(),
            title: "Dashboard".into(),
            menu_type: "menu".into(),
            owner_id: Some(crate::MODULE_ID.into()),
            ..Default::default()
        })
        .await
        .unwrap();
    catalog
        .save_menu(MenuRecord {
            id: "biz.mall".into(),
            title: "Mall".into(),
            menu_type: "menu".into(),
            path: Some("/biz/mall".into()),
            component_key: Some("mall".into()),
            owner_id: Some("forge.module.mall".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    catalog
        .save_role(RoleRecord {
            tenant_id: forge_kernel::core::SINGLE_TENANT_ID.into(),
            id: "role-admin".into(),
            name: "Administrator".into(),
            builtin: true,
            ..Default::default()
        })
        .await
        .unwrap();
    catalog
        .save_membership(crate::catalog::active_membership(
            "admin",
            forge_kernel::core::SINGLE_TENANT_ID,
            vec!["role-admin".into()],
            None,
        ))
        .await
        .unwrap();

    let descriptors = vec![
        forge_kernel::module::ModuleDescriptor::new(crate::MODULE_ID)
            .module_kind(forge_kernel::module::ModuleKind::Platform),
        forge_kernel::module::ModuleDescriptor::new("forge.module.mall")
            .module_kind(forge_kernel::module::ModuleKind::App),
    ];
    let surfaces = vec![
        (
            crate::MODULE_ID.into(),
            crate::platform_application_surface(),
        ),
        (
            "forge.module.mall".into(),
            forge_admin_runtime::ApplicationSurface {
                title: "Mall".into(),
                title_i18n: Default::default(),
                icon: None,
                sort: 10,
                home_path: "/biz/mall".into(),
            },
        ),
    ];
    let app_catalog = Arc::new(
        crate::app_catalog::AppCatalog::build(&descriptors, &surfaces).expect("catalog"),
    );

    let mut actor = actor("admin", &["*"], None);
    actor.user.is_platform_admin = true;
    actor.app_key = Some(forge_module_system_platform_key().to_string());

    let out = menus_tree(
        actor,
        State(catalog),
        State(scope()),
        State(app_catalog),
        State(platform_app_policy()),
        Query(BTreeMap::<String, String>::new()),
    )
    .await
    .unwrap();
    let ids: BTreeSet<&str> = out.0["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| n["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains("dashboard"), "{ids:?}");
    assert!(ids.contains("biz.mall"), "{ids:?}");
}
```

Adapt helpers (`actor`, `scope`, imports) to match existing test module style. If `platform_app_catalog()` only has system, build the two-app catalog as above instead of reusing it.

- [ ] **Step 2: Run test to verify it fails**

Run: `cargo test -p forge-module-system --lib routes::system::role_route_tests::menus_tree_platform_admin_sees_all_apps -- --nocapture`

Expected: FAIL — `biz.mall` filtered out when bound to platform.

- [ ] **Step 3: Skip filter for platform admin in `menus_tree`**

Replace the filter call block with:

```rust
let listed = catalog.list_menus().await.map_err(WebError::Internal)?;
let all = if crate::tenant::is_platform_admin_actor(&user) {
    listed
} else {
    filter_menus_by_app(listed, &app_key, app_catalog.as_ref())
};
let tree = authorized_menu_tree(&user.user.permissions, &granted, wildcard, all);
```

Do not change `resolve_menu_app` (platform admin still gets a bound key for response `app_key`).

- [ ] **Step 4: Run tests**

Run: `cargo test -p forge-module-system --lib routes::system::role_route_tests::menus_tree_ -- --nocapture`

Expected: PASS (including existing unbound / wildcard tests).

- [ ] **Step 5: Commit**

```bash
git add crates/modules/forge-module-system/src/routes/system/menus.rs crates/modules/forge-module-system/src/routes/system/mod.rs
git commit -m "fix(system): show all menus to platform admin sidebar"
```

---

### Task 3: Bypass Admin `app_scope` for platform admin

**Files:**
- Modify: `apps/forge-admin/server/src/wiring/route_mount.rs` (`app_scope_layer`)
- Test: add a focused unit test in the same file under `#[cfg(test)]` if none exists; otherwise add `apps/forge-admin/server/tests/app_scope_platform_admin.rs` only if host integration harness already covers auth extensions. Prefer an in-module test that invokes the layer logic via a small extracted helper to avoid spinning the full host.

**Interfaces:**
- Consumes: `forge_auth::CurrentUser` / `UserAccount.is_platform_admin`
- Produces: Platform-admin requests never return `app_scope_denied`; unbound non-admin still `app_selection_required`

Recommended extraction (keeps the layer thin and testable):

```rust
fn app_scope_allows(user: &forge_auth::CurrentUser, route_app_key: &str) -> AppScopeDecision {
    if user.user.is_platform_admin {
        return AppScopeDecision::Allow;
    }
    match user.app_key.as_deref() {
        None => AppScopeDecision::SelectionRequired,
        Some(bound) if bound == route_app_key => AppScopeDecision::Allow,
        Some(_) => AppScopeDecision::Denied,
    }
}

enum AppScopeDecision {
    Allow,
    SelectionRequired,
    Denied,
}
```

Wire `app_scope_layer` to match on this enum (existing response helpers).

- [ ] **Step 1: Write failing unit tests for `app_scope_allows`**

```rust
#[test]
fn platform_admin_may_cross_app_scope() {
    let mut user = /* minimal CurrentUser */;
    user.user.is_platform_admin = true;
    user.app_key = Some("forge.app.platform".into());
    assert!(matches!(
        app_scope_allows(&user, "forge.app.mall"),
        AppScopeDecision::Allow
    ));
}

#[test]
fn normal_user_denied_cross_app_scope() {
    let mut user = /* minimal CurrentUser */;
    user.user.is_platform_admin = false;
    user.app_key = Some("forge.app.platform".into());
    assert!(matches!(
        app_scope_allows(&user, "forge.app.mall"),
        AppScopeDecision::Denied
    ));
}
```

Build `CurrentUser` the same way other server unit tests do (copy from an existing host test helper if present).

- [ ] **Step 2: Run to verify fail / missing symbol**

Run: `cargo test -p forge-admin-server --lib app_scope_allows -- --nocapture`  
(If the package has no lib target, put the helper+tests in a `#[cfg(test)]` module and run `cargo test -p forge-admin-server app_scope -- --nocapture` with `-j1` if needed.)

Expected: compile fail or assertion fail before implementation.

- [ ] **Step 3: Implement helper + wire layer**

```rust
match app_scope_allows(&user, app_key) {
    AppScopeDecision::Allow => next.run(request).await,
    AppScopeDecision::SelectionRequired => app_selection_required(),
    AppScopeDecision::Denied => app_scope_denied(),
}
```

- [ ] **Step 4: Run tests PASS**

- [ ] **Step 5: Commit**

```bash
git add apps/forge-admin/server/src/wiring/route_mount.rs
git commit -m "fix(admin): waive app_scope for platform administrators"
```

---

### Task 4: Frontend post-login nav + docs

**Files:**
- Create: `apps/forge-admin/web/src/core/auth/post-login-nav.ts`
- Modify: `apps/forge-admin/web/src/runtime/auth/auth-provider.tsx`
- Create: `apps/forge-admin/web/tests/auth/post-login-nav.test.ts`
- Modify: `docs/ADR/030-module-kind-and-app-scope.md`
- Modify: `docs/UPGRADING.md`
- Modify: `docs/superpowers/specs/2026-12-15-platform-admin-console-nav-design.md` (Status → Approved)

**Interfaces:**
- Consumes: login response `{ app_key?: string | null; app_selection_required?: boolean; applications?: { app_key: string; home_path?: string }[] }`
- Produces: `shouldSelectApp(res): boolean`, `postLoginPath(res): string` (home from **bound** `app_key`, never `applications[0]` alone)

**Review fix:** Platform `ApplicationSurface.sort` is typically higher than business apps, so catalog order puts mall first. Using `applications[0].home_path` would send platform admins to `/biz/mall`.

- [ ] **Step 1: Write failing vitest**

`apps/forge-admin/web/tests/auth/post-login-nav.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { postLoginPath, shouldSelectApp } from "@/core/auth/post-login-nav";

describe("post-login-nav", () => {
  const manyApps = [
    { app_key: "forge.app.mall", home_path: "/biz/mall" },
    { app_key: "forge.app.platform", home_path: "/dashboard" },
  ];

  it("does not force picker when selection is not required even with many apps", () => {
    expect(
      shouldSelectApp({
        app_selection_required: false,
        app_key: "forge.app.platform",
        applications: manyApps,
      }),
    ).toBe(false);
  });

  it("lands on the bound app home_path, not applications[0]", () => {
    expect(
      postLoginPath({
        app_selection_required: false,
        app_key: "forge.app.platform",
        applications: manyApps,
      }),
    ).toBe("/dashboard");
  });

  it("routes to select-app when selection is required", () => {
    expect(
      shouldSelectApp({
        app_selection_required: true,
        applications: manyApps,
      }),
    ).toBe(true);
  });
});
```

- [ ] **Step 2: Run vitest — expect FAIL (module missing)**

Run: `pnpm --filter forge-admin-web exec vitest run tests/auth/post-login-nav.test.ts`

- [ ] **Step 3: Implement helper + wire auth-provider**

`post-login-nav.ts`:

```ts
export type PostLoginApp = { app_key?: string; home_path?: string | null };
export type PostLoginNavInput = {
  app_key?: string | null;
  app_selection_required?: boolean;
  applications?: PostLoginApp[];
};

export function shouldSelectApp(res: PostLoginNavInput): boolean {
  return res.app_selection_required === true;
}

export function postLoginPath(res: PostLoginNavInput): string {
  const apps = res.applications ?? [];
  const bound = res.app_key
    ? apps.find((app) => app.app_key === res.app_key)
    : undefined;
  return bound?.home_path || apps[0]?.home_path || "/dashboard";
}
```

In `auth-provider.tsx` login success path:

```ts
if (shouldSelectApp(res)) {
  navigate("/select-app", { replace: true });
  return;
}
navigate(postLoginPath(res), { replace: true });
```

Remove the `applications.length > 1` condition entirely.

- [ ] **Step 4: Docs**

ADR-030 §4 — after the bullet on menu filtering / route scope, add:

```markdown
- **Platform operator exception:** when `is_platform_admin` is true, login
  binds `forge.app.platform` without a picker; menu trees skip application
  filtering (RBAC / role `menu_ids` still apply); Admin `app_scope` checks are
  waived. Ordinary users keep picker + per-app menus + route scope.
```

UPGRADING — new short section dated 2026-12-15:

```markdown
## 2026-12-15: platform admin console navigation

Platform administrators no longer enter the application picker when multiple
apps are enabled: login binds `forge.app.platform`, the sidebar shows all
role-visible menus, and Admin route `app_scope` is waived for them. Ordinary
multi-app users are unchanged. No database migration.
```

Mark the design spec Status: `Approved`.

- [ ] **Step 5: Run vitest PASS + commit**

```bash
pnpm --filter forge-admin-web exec vitest run tests/auth/post-login-nav.test.ts
git add apps/forge-admin/web/src/core/auth/post-login-nav.ts \
  apps/forge-admin/web/src/runtime/auth/auth-provider.tsx \
  apps/forge-admin/web/tests/auth/post-login-nav.test.ts \
  docs/ADR/030-module-kind-and-app-scope.md \
  docs/UPGRADING.md \
  docs/superpowers/specs/2026-12-15-platform-admin-console-nav-design.md
git commit -m "fix(admin-web): stop forcing app picker when selection not required"
```

---

## Spec coverage check

| Spec requirement | Task |
|---|---|
| Super-admin default bind platform, no picker | Task 1 |
| Super-admin full sidebar ∩ RBAC | Task 2 |
| Super-admin waive `app_scope` | Task 3 |
| Ordinary multi-app unchanged | Tasks 1–3 keep existing branches / tests |
| Frontend not force `/select-app` on `applications.length > 1` | Task 4 |
| ADR-030 + UPGRADING | Task 4 |
| `validate_menu_app_domain` unchanged | no task (explicit non-goal) |
| Global tenant session unchanged | Task 1 keeps Global early-return |

## Placeholder / consistency self-review

- No TBD/TODO left in steps.
- `PLATFORM_APP_KEY` / `is_platform_admin` naming matches code.
- Frontend uses only `app_selection_required === true` (not truthy on missing).
- Frontend resolves home via bound `app_key` (review fix; not `applications[0]`).
- `forge-admin-server` exposes `src/lib.rs` (`pub mod wiring`), so `--lib` unit tests for `app_scope_allows` are valid.

## Plan review (pre-execution)

| Finding | Severity | Resolution |
|---|---|---|
| `postLoginPath` / auth-provider used `applications[0]` | Critical | Resolve by login `app_key` (patched above) |
| Host bin-only assumption | Low | Incorrect — `lib.rs` exists; Task 3 `--lib` OK |
| MFA login UI | Info | Completes via same auth-provider login handler / session stamp; no second `length > 1` path found |
