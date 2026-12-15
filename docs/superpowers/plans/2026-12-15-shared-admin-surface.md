# ProductShellSurface Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One shell-composition mechanism (`ProductShellSurface`) so product apps embed explicit capability packs (identity, dict, content) via projected menus + derived route allowlists—with synthetic sidebar dirs, required/optional includes, and no cross-app tree hacks.

**Architecture:** Providers contribute `ProductShellSurface` (menu subset + derivable prefixes). Products declare `ProductShellIncludes { required, optional }`. Host builds `ProductShellIndex`, derives/overrides route prefixes from a single registry, projects menus under synthetic dirs in `menus_tree`, and extends `evaluate_app_scope` with allowlists. Same path for system- and cms-provided surfaces. Platform-admin console unchanged. Hosted unchanged in W0.

**Tech Stack:** Rust (`forge-admin-runtime`, `forge-module-system`, `forge-module-cms`, mall/crm, `forge-auth`, `forge-admin-server`), Axum, cargo test.

## Global Constraints

- Spec: `docs/superpowers/specs/2026-12-15-shared-admin-surface-design.md` (revised review).
- Type name: **`ProductShellSurface`** (alias `SharedAdminSurface` = type alias deprecated OK for one cycle).
- One mechanism only; no separate “platform embed” code path.
- Prefixes: derive + `shell_route_overrides` single table; fail if empty after merge.
- Sidebar: synthetic embed dirs in tree DTO only (no DB rewrite).
- Includes: `required` must resolve; `optional` skip if surface absent.
- No config UI; no whole-tree projection; no silent app switch; no Hosted merge in W0.
- Prefer `-j1` if server tests OOM.

## File map

| File | Role |
|---|---|
| `forge-admin-runtime/src/shared_surface.rs` | `ProductShellSurface`, `ProductShellIncludes` |
| `forge-module-system/src/product_shell.rs` | `ProductShellIndex`, ancestor/synthetic helpers |
| `forge-module-system/src/shell_route_overrides.rs` (or section in product_shell) | identity/dict hand-route prefix table |
| `forge-module-cms/...` | `content.editorial` + optional override prefixes |
| mall/cms/crm `lib.rs` | `product_shell_includes()` |
| `wiring/shared_surfaces.rs` | collect defs/includes |
| `menus.rs` / `route_mount.rs` / `forge-auth` | projection + scope |
| docs | ADR / UPGRADING / i18n |

---

### Task 1: Types

**Produces:**

```rust
pub struct ProductShellSurface { id, title, title_i18n, provider_id, menu_ids, route_prefixes }
pub struct ProductShellIncludes {
    pub required: &'static [&'static str],
    pub optional: &'static [&'static str],
}
pub type SharedAdminSurface = ProductShellSurface; // transitional alias
```

- [ ] Failing validate tests → implement → PASS → commit `feat(admin-runtime): add ProductShellSurface`

---

### Task 2: `ProductShellIndex` + prefix merge

**Produces:** `build(surfaces, includes_per_app, known_menus, prefix_resolve: impl Fn...)`, `get`, helpers for synthetic projection input.

Rules: required hard-fail; optional soft; merge derived prefixes; duplicate id fail.

- [ ] Tests: optional missing OK; required missing fail; prefixes non-empty after resolve.
- [ ] Commit `feat(system): ProductShellIndex with required/optional includes`

---

### Task 3: Surfaces, overrides, includes, host collect

- system: `identity.staff`, `dict.shared` + overrides for `/admin/users|roles|depts|dict-*` (+ CRUD prefixes if mounted).
- cms: `content.editorial` (`content.cms`, `/admin/cms/content`).
- mall: required identity+dict, optional `content.editorial`.
- cms/crm: required identity+dict only.
- Host cfg collect; wire `SharedProductShellIndex` into `SystemState`.

- [ ] Boot test / unit: mall+cms → content in index; logic for optional documented.
- [ ] Commit `feat(modules): contribute shell surfaces and product includes`

---

### Task 4: `menus_tree` synthetic projection

- Platform admin: unchanged.
- Else: primary ∪ embedded under synthetic dirs (`shell.embed.identity`, `shell.embed.content`, …) with titles 组织与权限 / 内容 / …
- Assert mall tree does **not** top-level show provider title「身份与权限」as the platform dir; shows synthetic title instead.
- Assert `content.cms` under synthetic content when optional present.

- [ ] Commit `feat(system): project shell surfaces under synthetic menu dirs`

---

### Task 5: `app_scope` allowlist + register hand routes

- Extend `evaluate_app_scope(user, route_app_key, allow_prefixes, path)`.
- Register identity/dict → platform; cms content → `forge.app.cms`.
- Layer uses shell allowlist.

- [ ] Tests: mall→users allow; mall→tenants deny; mall→cms content allow when in shell.
- [ ] Commit `feat(admin): scope hand routes and honor shell allowlists`

---

### Task 6: Docs

- ADR-030: ProductShellSurface, one mechanism, synthetic dirs, vs Hosted.
- UPGRADING: sidebar + newly scoped identity routes.
- Spec status Approved; i18n apps hint 只读编目.

- [ ] Commit `docs: ProductShellSurface shell composition`

---

## Spec coverage

| Spec | Task |
|---|---|
| Rename / one mechanism | T1, T6 |
| required/optional | T2, T3 |
| Prefix derive + overrides | T2, T3 |
| Synthetic dirs | T4 |
| content.editorial | T3–T5 |
| Scope harden | T5 |
| Hosted untouched | Global |

## Review amendments vs prior plan

- Dropped false split of “platform embed vs app embed” codepaths.
- Added synthetic dirs, optional includes, prefix single-source discipline.
- Renamed type to `ProductShellSurface`.
