# Application Menu Roots (W1c) Implementation Plan

> **Superseded naming:** `validate_plugin_menu_mounts` is now
> `validate_hosted_menu_mounts`; “plugin menus” means **Hosted** module menus
> ([ADR-030](../../ADR/030-module-kind-and-app-scope.md) R8).

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [x]`) syntax for tracking.

**Goal:** Make every Admin menu belong to exactly one application root, retire
the `business` directory, and enforce that Hosted module menus sit inside a declared
host application subtree (ADR-030 R8).

**Architecture:** Application roots are ordinary `MenuSeed` directories whose id
equals the `app_key` (`forge.app.mall`, `forge.app.cms`, `forge.app.crm`,
`forge.app.platform`). Seeds stay the source of truth; the host validates the
merged seed graph before persisting. W1c does not filter by session yet; that is
W3.

**Tech Stack:** `forge_admin_runtime` `MenuSeed`/`MenuContribution`, host
`wiring/menu_seeds_fixture.rs`, `database/seeders/menus.rs`,
`forge-module-system` menu sync, Admin web nav tree.

**Spec:** `docs/superpowers/specs/2026-12-14-module-kind-app-scope-design.md`
**Decision:** `docs/ADR/030-module-kind-and-app-scope.md` §4

## Global Constraints

- Menu `owner_id` stays the contributing module id; no `plugin_id`, no second
  ownership field.
- App root id is the `app_key`; do not invent a parallel key.
- The `business` directory is removed, not kept empty. Member, messaging and crm
  menus must be re-parented in the same change.
- Menu seeding remains declaration-driven; do not hand-insert rows.
- Seed-time parent validation must fail closed; today
  `catalog.sync_menu_seeds` persists parents without validation.
- Do not commit unless the human partner explicitly authorizes commits.

## Target Tree

| Root (`parent_id = None`) | Owner | Home path | Children (existing ids) |
|---|---|---|---|
| `forge.app.platform` | `forge.module.system` | `/dashboard` | `dashboard`, `system`, `monitor`, `ops`, `profile`, `capabilities`, `member`, `ops.messaging`, `ops.assistant`, `ops.kb` |
| `forge.app.mall` | `forge.module.mall` | `/biz/mall` | `biz.mall` (page), `biz.distribution` (plugin) |
| `forge.app.cms` | `forge.module.cms` | `/content/cms` | `content.cms` |
| `forge.app.crm` | `forge.module.crm` | `/biz/crm/workbench` | `crm.workbench` (page), `biz.crm` (dir and its children) |

Sort order: mall 10, cms 20, crm 30, platform 900. `dashboard` becomes a
platform child; a later wave may add per-app dashboards. The home path is
stored in each root's `redirect` seed (CRM uses `/biz/crm/workbench`).

## Tasks

### Task 1 — App root seeds

- [x] `forge-module-system`: add `forge.app.platform` dir seed (owner
      `forge.module.system`, `menu_type = "dir"`, `redirect = "/dashboard"`,
      icon, sort 900); re-parent `dashboard`, `system`, `monitor`, `ops`,
      `profile`, `capabilities` to it.
- [x] `forge-module-mall`: change `biz.mall` from a top-level page to a child of
      a new `forge.app.mall` dir; the dir carries title/icon/sort and
      `redirect = "/biz/mall"`.
- [x] `forge-module-cms`: add `forge.app.cms` dir
      (`redirect = "/content/cms"`); re-parent `content.cms`.
- [x] `forge-module-crm`: add `forge.app.crm` dir
      (`redirect = "/biz/crm/workbench"`); re-parent the existing `biz.crm` dir
      (keep its children). Add a `crm.workbench` page seed under the root and a
      minimal workbench page (`apps/forge-admin/web/src/modules/biz/crm/workbench`,
      dashboard archetype, registered component key) so the home path resolves.
- [x] Update the `system` seed test that asserts the top-level menu list
      (`crates/modules/forge-module-system/src/lib.rs`, expected
      `["dashboard","system","business","monitor","ops"]`) and any builtin role
      `menu_ids` that reference `business`; `grep -rn '"business"' crates` must
      only match deleted/temporary fixtures.
- [x] Remove the `business` dir seed from system.
- [x] Re-parent `member`, `ops.messaging`, `ops.assistant`, `ops.kb` to
      `forge.app.platform`.

### Task 2 — Plugin mount

- [x] `forge-module-distribution`: re-parent `biz.distribution` to
      `forge.app.mall`; keep `owner_id = forge.module.distribution`.
- [x] Confirm no plugin seed has `parent_id = None`.

### Task 3 — R8 validation

- [x] Add `validate_plugin_menu_mounts(seeds, describe)` next to the host
      contribution merge (`apps/forge-admin/server/src/wiring/modules.rs`).
      For every seed whose owner module has `module_kind = Plugin`, walk
      `parent_id` to a root; the root id must equal an `app_key` of a declared
      host. Missing parent, orphan root or non-host root fails boot with the
      plugin id and menu id.
- [x] Add `validate_app_menu_roots(seeds)` for all seeds: every root is either
      an app root (`forge.app.*`) or an explicitly global menu; `business` is
      rejected.
- [x] Call both after contributions merge and before `apply_menu_seeds`.
- [x] Add a seed-graph guard to `apply_menu_seeds` (system `lib.rs`) so a parent
      that does not exist in the merged seed set fails instead of persisting an
      orphan.

### Task 4 — Frontend

- [x] Nav shaping (`core/menu/runtime.ts` `toNavTree`) renders app roots as
      first-level groups; no code change should be needed if the tree is already
      generic, but verify icon/title rendering for four-level nesting.
- [x] Bump the menu cache namespace (`runtime/menu-cache.ts`) so stale
      `business` trees are not served.
- [x] Add a menu-tree snapshot test for each app root.

### Task 5 — Tests

- [x] Menu seed tests: every root id is `forge.app.*`; no `business` id; each
      plugin seed root is a host app key.
- [x] Negative tests: plugin menu with `parent_id = None` fails; plugin menu
      rooted in a non-host app fails; orphan parent fails at seed sync.
- [x] `rbac_menu_coverage` and `admin_spec_coverage` updated for the new roots
      and menu counts.
- [x] Regenerate the Admin schema and web spec if menu metadata changed.

### Task 6 — Acceptance

- [x] Admin profile boots; the sidebar shows 商城 / 内容 / 客户 / 平台管理.
- [x] 分销 appears under 商城; 会员 and 消息 appear under 平台管理.
- [x] 客户应用首页落到 `/biz/crm/workbench`，工作台页面可打开，不是首个列表页。
- [x] `grep -rn '"business"' crates apps` returns no seed (tests may keep
      historical fixtures only if clearly named).
- [x] `powershell -File scripts/check-standards.ps1`
- [x] `node scripts/check-admin-frontends.mjs`
- [x] `cargo test -p forge-module-system -p forge-admin-server`

## Risks

- Existing databases keep the old `business` row. Menu sync must not resurrect
  it; document a one-line operator cleanup in `UPGRADING.md` if the upsert does
  not remove missing seeds.
- Deep-link paths change when the nav tree nests deeper. The frontend router
  uses absolute paths from seeds, so verify `/biz/mall` still resolves and only
  the sidebar grouping changes.
- Moving assistant menus into the platform root couples the assistant feature to
  the platform app; if assistant later becomes an app, only its root seed moves.
