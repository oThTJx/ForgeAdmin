# App Menu Flat Nav Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` (recommended) or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.
>
> **Revised 2026-12-15** after source review: seeder v13, owner ancestor
> fallback, `forge.host.*`, parent/child same-app validation, merged signature
> sweep, frontend contract rewrite, UPGRADING corrected.

**Goal:** Remove `forge.app.*` menu shells so each bound application’s real
menus (and Hosted feature directories) appear as sidebar top-level items, while
app scope uses `resolve_menu_app_key` (owner + ancestor fallback).

**Architecture:** Drop application root seeds. Add `ApplicationSurface` for
picker metadata. Rebuild `AppCatalog` from descriptors + surfaces. Share one
`resolve_menu_app_key` for filter, R8, and parent/child domain checks. Bump
`MenusSeeder` to v13 so sync deletes stale roots. Allow Hosted top-level dirs.

**Tech Stack:** Rust (`forge_admin_runtime`, `forge-module-system`, App/Hosted
modules, `forge-admin-server` wiring/seed), Admin web menu cache + vitest,
ADR-030 / UPGRADING.

**Spec:** [`docs/superpowers/specs/2026-12-15-app-menu-flat-nav-design.md`](../specs/2026-12-15-app-menu-flat-nav-design.md)

## Global Constraints

- Vocabulary: Module / Bundle / Profile / Seam / Contribution; Hosted ≠
  installable plugin; no `plugins/` trees.
- No persistent `app_key` column on menus; never assign `forge.module.*`
  `owner_id` to admin-created rows (seed sync would delete them as stale).
- `resolve_menu_app_key` is the single resolver for filter + domain validation.
- Hosted multi-host: first resolvable host only (document; do not “fix”).
- Do not commit unless the human partner explicitly authorizes commits.
- After structural changes: `powershell -File scripts/check-standards.ps1`;
  frontend `node scripts/check-admin-frontends.mjs`.

## File map

| File | Responsibility |
|---|---|
| `crates/runtime/forge-admin-runtime/src/menu_seed.rs` | `ApplicationSurface` |
| `crates/modules/forge-module-system/src/app_catalog.rs` | Catalog, owner map, `resolve_menu_app_key`, filter |
| `apps/forge-admin/server/src/wiring/menu_app_validate.rs` | id ban, R8, parent/child same-app |
| `apps/forge-admin/server/src/wiring/app_surfaces.rs` | Collect surfaces |
| `apps/forge-admin/server/src/host.rs` | `AppCatalog::build(..., surfaces)` |
| `apps/forge-admin/server/src/seed/menus.rs` + `seed/mod.rs` | MenusSeeder **v13** + assertion |
| App/Hosted/platform module `lib.rs` / menus | Surfaces, flatten, sort, reparent |
| `…/routes/system/menus.rs`, `apps.rs`, `mfa.rs`, `system/mod.rs` | Call-site sweep |
| `…/settings/tests/settings_surface.rs` | parent assertion |
| `apps/forge-admin/web/…/menu-cache.ts`, `menu-runtime.test.ts` | v4 + flat nav contracts |
| `docs/ADR/030-…`, `docs/UPGRADING.md` | Amend + supersede W1c |

---

### Task 1: `ApplicationSurface` type

**Files:**
- Modify: `crates/runtime/forge-admin-runtime/src/menu_seed.rs`
- Modify: `crates/runtime/forge-admin-runtime/src/lib.rs`

**Interfaces — Produces:**

```rust
#[derive(Debug, Clone)]
pub struct ApplicationSurface {
    pub title: String,
    pub title_i18n: BTreeMap<String, String>,
    pub icon: Option<String>,
    pub sort: i32,
    pub home_path: String,
}
```

- [ ] **Step 1:** Add struct (no `app_key` field); re-export from `lib.rs`.
- [ ] **Step 2:** `cargo check -p forge-admin-runtime` → success.
- [ ] **Step 3:** Commit only if human authorized.

---

### Task 2 (W0): Resolver + catalog + filter + validators + **all call sites** + seeder v13

> Do **not** expect green after a partial sub-step. Finish this whole task before
> claiming PASS. Intermediate compile breakage while editing is expected.

**Files:**
- Modify: `crates/modules/forge-module-system/src/app_catalog.rs`
- Modify: `crates/modules/forge-module-system/src/routes/system/menus.rs`
- Modify: `crates/modules/forge-module-system/src/routes/system/mod.rs` (tests)
- Modify: `crates/modules/forge-module-system/src/routes/apps.rs` (tests)
- Modify: `crates/modules/forge-module-system/src/routes/mfa.rs` (tests)
- Modify: `apps/forge-admin/server/src/wiring/menu_app_validate.rs`
- Modify: `apps/forge-admin/server/src/wiring/modules.rs` (call new validators)
- Create: `apps/forge-admin/server/src/wiring/app_surfaces.rs` (+ `mod` in wiring)
- Modify: `apps/forge-admin/server/src/host.rs`
- Modify: `apps/forge-admin/server/src/seed/menus.rs` → version **13**, checksum
  `v13-flat-app-menus`
- Modify: `apps/forge-admin/server/src/seed/mod.rs` assertions (~430)
- Modify: `apps/forge-admin/server/tests/catalog.rs`, `menu_seeds_fixture.rs` imports
  (fixture seed shape may still fail until Task 3 — keep compile-clean; temporarily
  `#[ignore]` fixture body **only if** seeds still contain app roots, or land Task 3
  in the same PR wave — prefer completing Task 3 before un-ignoring)
- Add thin `application_surface` / `platform_application_surface` on
  system/mall/cms/crm (copy from former root title/icon/sort/redirect) so host
  compiles even before seed flatten

**Interfaces — Produces:**

```rust
impl AppCatalog {
    pub fn build(
        descriptors: &[ModuleDescriptor],
        surfaces: &[(String, ApplicationSurface)],
    ) -> Result<Self, String>;

    /// Descriptor map + `forge.host.*` → platform. Unknown module → None.
    pub fn app_key_for_menu_owner(&self, owner_id: &str) -> Option<&str>;
}

/// Shared resolver (filter + domain validation).
pub fn resolve_menu_app_key(
    menu: &MenuRecord, // or a minimal trait: id, parent_id, owner_id
    by_id: &HashMap<String, MenuRecord>,
    catalog: &AppCatalog,
) -> Option<String>;

pub fn filter_menus_by_app(
    menus: Vec<MenuRecord>,
    app_key: &str,
    catalog: &AppCatalog,
) -> Vec<MenuRecord>;

pub fn validate_menu_seed_ids(seeds: &[MenuSeed]) -> Result<(), String>;
pub fn validate_hosted_menu_mounts<F>(...) -> Result<(), String>;
pub fn validate_menu_app_domains<F>(seeds: &[MenuSeed], describe: F) -> Result<(), String>;
```

`resolve_menu_app_key` rules (must match spec §4.2):
1. If `owner_id` is `Some`, use `catalog.app_key_for_menu_owner` (implement
   `forge.host.` prefix → `PLATFORM_APP_KEY` **before** map lookup miss).
2. Else walk parents; first ancestor with `owner_id` wins.
3. Cycle / missing parent / no owner anywhere → `None`.

`validate_menu_seed_ids`: reject `id == "business"` OR
`id.starts_with("forge.app.")` (full prefix).

`validate_menu_app_domains`: for every seed with `parent_id`, both child and
parent must resolve to the same `Some(app_key)` using the same resolver logic
adapted to `MenuSeed` (owner_id is `String` on seeds — always Some for seeds;
still required so Hosted under wrong-app UX dir fails).

`validate_hosted_menu_mounts`: allow `parent_id = None`; require resolved host
app_key ∈ declared hosts; do not walk to `forge.app.*` root.

- [ ] **Step 1: Write / rewrite unit tests first** in `app_catalog.rs` and
  `menu_app_validate.rs` covering:
  - catalog from surfaces (missing App surface fails)
  - filter keeps mall + distribution; drops platform
  - filter keeps `owner_id=None` child under `system` for platform
  - filter keeps `forge.host.mcp` owned top-level for platform
  - `validate_menu_seed_ids` rejects `forge.app.mall` and `forge.app.mall.tools`
  - hosted top-level OK; hosted with unresolvable host fails
  - domain: child under parent of different app_key fails

- [ ] **Step 2: Implement catalog/resolver/filter/validators + surfaces module +
  host wiring + seeder v13.**

Seeder:

```rust
fn version(&self) -> u64 { 13 }
fn checksum(&self) -> &str { "v13-flat-app-menus" }
```

Comment: `// v13: flat app nav — drop forge.app.* roots`.

`seed/mod.rs`: `assert_eq!(…version(), 13); assert_eq!(…checksum(), "v13-flat-app-menus");`

Update **every** `AppCatalog::build` / `filter_menus_by_app` call site in the
system crate and server tests in this same task (grep to confirm zero old
signatures).

`host.rs`:

```rust
let surfaces = crate::wiring::app_surfaces::collected_application_surfaces();
let app_catalog = Arc::new(
    AppCatalog::build(&app_descriptors, &surfaces)
        .map_err(|e| format!("app catalog: {e}"))?,
);
```

`wiring/modules.rs`: call `validate_menu_seed_ids`, `validate_hosted_menu_mounts`,
`validate_menu_app_domains`.

- [ ] **Step 3: Grep call-site clean**

```bash
rg -n "AppCatalog::build\(" crates apps --glob "*.rs"
rg -n "filter_menus_by_app\(" crates apps --glob "*.rs"
rg -n "validate_app_menu_roots" crates apps --glob "*.rs"
```

Expected: only new signatures; no `validate_app_menu_roots`.

- [ ] **Step 4: Run focused tests**

```bash
cargo test -p forge-module-system app_catalog -- --nocapture
cargo test -p forge-admin-server menu_app_validate -- --nocapture
cargo test -p forge-admin-server --test catalog -- --nocapture
cargo test -p forge-admin-server seed -- --nocapture
```

Expected: PASS for the above. `menu_seeds_fixture` may still fail on seed
content until Task 3 — if it fails compile-free on assertions only, either
`#[ignore = "until flat seeds"]` with a comment pointing to Task 3, or finish
Task 3 before removing ignore.

- [ ] **Step 5:** Commit only if human authorized.

---

### Task 3 (W1): Flatten seeds + sort + reparent

**Files:**
- `crates/modules/forge-module-system/src/lib.rs` — delete `forge.app.platform`;
  former children `parent_id: None`; `member` sort **22**
- `forge-module-member` — `parent_id: None`, sort 22 if set on that seed
- `forge-module-messaging` — `ops.messaging` **parent = `ops`** (not platform, not
  top-level)
- `forge-module-assistant/src/menus.rs` — `ops.assistant` / `ops.kb` **parent = `ops`**
- `forge-module-settings` — `parent_id: None` (or under a real UX dir if already
  intended); update `tests/settings_surface.rs` (`parent_id` no longer
  `forge.app.platform`)
- `forge-module-mall` / `cms` / `crm` — delete app roots; pages/dirs that hung on
  roots → `parent_id: None`
- `forge-module-distribution` — `biz.distribution.parent_id = None`
- System nav test `product_navigation_uses_operator_domains` — assert no
  `forge.app.*` roots; visible top-level includes `dashboard`/`system`/`ops`;
  assert `member` sort 22 and ordering vs `system`
- Un-ignore / fix `menu_seeds_fixture.rs`: roots must not start with `forge.app.`;
  run `validate_*`; hosted distribution may be root

**Do not** spend effort scrubbing builtin role seeds for `forge.app.platform`
unless grep finds hits — verify with:

```bash
rg -n "forge.app.platform" crates/modules --glob "*.rs"
```

- [ ] **Step 1:** Update failing tests/assertions first (`settings_surface`,
  system nav, distribution parent, cms/mall/crm contribution tests).
- [ ] **Step 2:** Apply seed edits + sorts + reparents.
- [ ] **Step 3:**

```bash
cargo test -p forge-module-system -p forge-module-mall -p forge-module-cms \
  -p forge-module-crm -p forge-module-distribution -p forge-module-settings \
  -p forge-module-member -p forge-module-messaging -p forge-module-assistant -- --nocapture
cargo test -p forge-admin-server --test menu_seeds_fixture -- --nocapture
```

Expected: PASS

- [ ] **Step 4:** Commit only if human authorized.

---

### Task 4 (W2): Frontend contracts + docs

**Files:**
- `apps/forge-admin/web/src/runtime/menu-cache.ts` — `v3` → **`v4`**
- `apps/forge-admin/web/tests/shell/menu-cache.test.ts` — prefix expectation
- `apps/forge-admin/web/tests/admin/menu-runtime.test.ts` — **replace**
  `keeps forge.app.* roots as first-level nav groups` with flat-nav cases:
  - top-level `biz.mall` + top-level `biz.distribution` dir both appear
  - top-level `dashboard` / `system` dir without `forge.app.platform` shell
  - keep existing “top-level menu path renders” coverage
- `docs/ADR/030-module-kind-and-app-scope.md` §4 + R8 — per spec §10
- `docs/superpowers/specs/2026-12-14-module-kind-app-scope-design.md` — superseded
  pointer on §3.4「应用根」
- `docs/UPGRADING.md`:
  - Mark `## 2026-12-14: application menu roots (W1c)` as **superseded** by flat nav
  - Add `## 2026-12-15: flat application menus (no forge.app.* roots)`:
    - MenusSeeder **v13** re-runs sync; deletes stale `forge.app.*` seed rows and
      cleans role `menu_ids`
    - If `FORGE_RUN_SEEDS=false`, manually delete those rows / clean roles or
      run seeds once
    - Menu cache `forge_menu_tree:v4`

`host_title` in `catalog.rs`: **verify only** (already prefers `AppCatalog`
titles) — no code change unless tests fail.

- [ ] **Step 1:** Rewrite frontend tests (TDD: change expectations, run vitest,
  bump cache).
- [ ] **Step 2:** ADR + UPGRADING + superseded pointer.
- [ ] **Step 3:**

```bash
node scripts/check-admin-frontends.mjs
# repo-usual vitest for menu-runtime + menu-cache
```

Expected: PASS

- [ ] **Step 4:** Commit only if human authorized.

---

### Task 5: Acceptance

- [ ] **Step 1: Grep guards**

```bash
rg -n "id: \"forge.app\." crates/modules apps/forge-admin --glob "*.rs"
rg -n "parent_id: Some\(\"forge.app\." crates/modules --glob "*.rs"
rg -n "validate_app_menu_roots" apps crates --glob "*.rs"
```

Expected: no seed/validator hits (docs OK).

- [ ] **Step 2: Gates**

```bash
powershell -File scripts/check-standards.ps1
powershell -File scripts/check-dep-edges.ps1
node scripts/check-admin-frontends.mjs
cargo test -p forge-module-system -p forge-module-mall -p forge-module-cms \
  -p forge-module-crm -p forge-module-distribution -p forge-module-settings \
  -p forge-admin-server
```

- [ ] **Step 3: Manual / local boot**

1. Platform: no「平台管理」shell; member after system; messaging under 运维.
2. Mall: no「商城」shell; 分销 top-level dir.
3. Create a menu under `system` in UI (owner empty) → still visible on platform.
4. With `mcp-http`: `ops.mcp` visible on platform.
5. Fresh DB or upgraded ledger shows menus seeder v13 applied.

---

## Spec coverage

| Spec | Task |
|---|---|
| Surface + catalog | 1, 2 |
| resolve + filter + host.* + ancestor | 2 |
| validators (prefix, R8, same-app) | 2 |
| Seeder v13 / checksum / seed assert | 2 |
| Flatten / sort / ops reparent / distribution | 3 |
| settings_surface + fixtures | 3 |
| Frontend + ADR + UPGRADING | 4 |
| Acceptance | 5 |

## Deliberately not in plan

- Changing `host_title` implementation without a failing test.
- Assigning module `owner_id` to admin-created menus.
- Multi-host Hosted menu splitting.
