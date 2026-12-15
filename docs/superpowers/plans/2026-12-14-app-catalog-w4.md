# Application Catalog And End-To-End Closeout (W4) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Show operators which applications and plugins this deployment contains,
with host requirements, without pretending they can be installed at runtime.
Close the program with end-to-end coverage and documentation alignment.

**Architecture:** The catalog is read-only and derived from the boot registry
plus the resolved profile: `module_kind`, `hosts`, compiled (feature) and
enabled (profile) are facts, not toggles. The page lives in the platform
application. Enabling or disabling remains a profile/bundle/feature operation.

**Tech Stack:** `forge-admin-server` catalog (`catalog.rs`, resolved profile,
generated registry), Admin web page + spec generation, existing Playwright e2e.

**Spec:** `docs/superpowers/specs/2026-12-14-module-kind-app-scope-design.md`
**Decision:** `docs/ADR/030-module-kind-and-app-scope.md` §4, §7

## Global Constraints

- No runtime install/uninstall controls. The page is read-only.
- The catalog must not invent a second module table: read descriptors from the
  generated registry and enablement from `ResolvedProfile`.
- Plugin cards state the host application; a plugin is never listed as an app.
- Internal modules never appear.
- Do not commit unless the human partner explicitly authorizes commits.

## Tasks

### Task 1 — Catalog API

- [ ] Extend `apps/forge-admin/server/src/catalog.rs` with
      `GET /admin/app-catalog` (platform scope):
      - apps: `app_key`, title/icon (from the root menu seed), `home_path`,
        `enabled`, `compiled`, granted-user count (optional);
      - plugins: module id, title (from its menu seed if present), `hosts`,
        `enabled`, `compiled`, whether every host is enabled;
      - never include `module_kind = Internal`.
- [ ] Response shape is stable and covered by a server test; no secrets.
- [ ] Add the route to the platform application scope and the OpenAPI surface.

### Task 2 — Admin page

- [ ] New page under 平台管理 → 应用管理, two columns: 应用 / 插件.
- [ ] App card: title, icon, status (已启用 / 未启用 / 未编译), menu root path.
- [ ] Plugin card: title, `需要：商城` (host titles resolved), disabled badge when
      a host is off, note that it is enabled through the profile.
- [ ] Register the page in `runtime/page-archetypes.ts`; add zh/en i18n keys.
- [ ] Regenerate the Admin schema and `web/src/spec/generated.ts`.

### Task 3 — End-to-end

- [ ] Single-grant user: login goes straight into the app and lands on its
      `home_path`; no picker.
- [ ] Zero-grant user: login is rejected with `no_app_granted`; no empty shell.
- [ ] Multi-grant user: picker → mall; sidebar shows 商城 → 分销; 内容/客户 are
      absent; direct crm API call returns `403 app_scope_denied`.
- [ ] Switch application from the layout; menus and default route change; stale
      cache is not served.
- [ ] Platform operator switches tenant: a global grant keeps the bound app; a
      tenant-only grant that disappears in the new tenant opens the picker.
- [ ] CRM grant lands on `/biz/crm/workbench`, not a list page.
- [ ] `ui.multi_app.enabled=false` with one business grant skips the picker; with
      multiple business grants login fails loudly; platform-only users enter the
      platform application.
- [ ] Platform admin can open 平台管理 → 应用管理; the page lists plugins with
      their host and has no toggle controls.
- [ ] Plugin without its host enabled is not reachable and its composer profile
      is rejected (regression guard for R2).

### Task 4 — Closeout

- [ ] Flip ADR-030 to Accepted and record the accepted date.
- [ ] Confirm ADR-021 amendment, `docs/STANDARDS.md` §0/§1, and
      `crates/modules/README.md` match the implemented kinds, hosts and app
      roots.
- [ ] Update `docs/USER-GUIDE.md` (application access, switching, catalog) and
      `docs/FRONTENDS.md` (login picker, app-scoped menus).
- [ ] `docs/superpowers/README.md`: mark W1a–W4 implemented with links.
- [ ] `CHANGELOG.md`: one entry for the program, including breaking changes
      (orders/affiliate removal, sync accrual removal, session schema).
- [ ] Final gates: `check-standards`, `check-dep-edges`, `check-registry-matrix`,
      `check-admin-frontends`, `check-canonical-architecture`.
- [ ] Final grep audit: no `plugins/` tree, no `forge-plugin-*`, no
      `distribution_hooks`, no mall → distribution reference, no `business`
      menu seed.

## Acceptance

- Operator can answer "what apps and plugins does this deployment contain, and
  what does each plugin require" from the UI alone.
- Every menu belongs to exactly one application; every plugin menu sits under
  its host application.
- No path exists to enable a plugin without its host, or to call an API outside
  the bound application.
- Program docs, ADR status and plan index agree with the code.

## Risks

- "Compiled" and "enabled" differ per Cargo feature and profile; the page must
  show both rather than a single boolean.
- Counting grants per app can be expensive in large tenants; if it is, drop the
  count from v1 instead of adding a cache.
- The catalog page can drift into a storefront. Keep it read-only; selling or
  installing applications is a separate decision and a separate ADR.
