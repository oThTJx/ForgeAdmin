# Application Access Scope (W3) Implementation Plan

> **Superseded naming / status:** Implemented. Wherever this plan says
> **Plugin**, read **Hosted** ([ADR-030](../../ADR/030-module-kind-and-app-scope.md)).

> **For agentic workers:** REQUIRED SUB-SKILL: Use
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let an admin user hold one or more application grants, bind one
application to the session after login, and see only that application's menus
and APIs. Consume the MT2 typed settings key `ui.multi_app.enabled` (no
settings implementation in this wave).

**Architecture:** Applications are derived at boot from `ModuleKind::App` plus
the built-in platform application. Grants use the same scope model as MT2
settings: `scope` (`deployment|tenant`) + nullable `tenant_id` with CHECK (no
empty-string global). Rows match the effective tenant from the MT1 session
binding plus deployment-scoped grants. The session gains optional `app_key`,
revalidated on every request. Menus filter by application root; app-scope
middleware rejects cross-app calls. Settings come from MT2; W3 only reads
`ui.multi_app.enabled`.

**Tech Stack:** `forge-auth` session store, `forge-module-system` routes and
RBAC, `forge-web-axum` route catalog, `forge-module-settings` (delivered by
MT2, read-only here), `forge_admin_runtime` menus, Admin web (login, layout,
menu provider).

**Spec:** `docs/superpowers/specs/2026-12-14-module-kind-app-scope-design.md`
**Decision:** `docs/ADR/030-module-kind-and-app-scope.md` §4, §5
**Depends on:** ADR-031 and MT1/MT2 (membership, session tenant binding, tenant
roles) for every tenant-aware statement in this plan.

## Global Constraints

- Applications are enabled at deploy time; this wave adds authorization scope,
  not runtime module loading.
- `app_key` namespace is `forge.app.*`; real apps derive from the module id,
  platform is `forge.app.platform`. Keys come from the boot catalog, not a
  table.
- Permission codes do not change; the application is an outer gate.
- Settings are not implemented here: MT2 owns `forge_settings`, deletes
  `/admin/params`/`system.param.*`, and exposes the typed key; W3 reads one key.
- Unbound session behavior is explicit and fail-closed
  (`403 app_selection_required`).
- Tenant columns/fields follow the MT4 shared UI policy; W3 adds no page-local
  tenant controls and no tenant writes.
- Do not commit unless the human partner explicitly authorizes commits.

## Tasks

### Task 1 — Application catalog

- [x] Add an `AppCatalog` built at boot from merged contributions:
      - roots = menu seeds with `parent_id = None` and an id in `forge.app.*`;
      - each root resolves to an owning enabled module;
      - expose `app_key`, title, title_i18n, icon, sort, `home_path` (root
        `redirect` or first visible leaf), and whether it is the platform
        application;
      - exclude `ModuleKind::Internal` modules from the catalog entirely; they
        are never listed or grantable.
- [x] Add `app_key_for_module(descriptor, app_of_host)`:
      App → `forge.app.<name>`, Plugin → its host application, Platform →
      `forge.app.platform`.
- [x] Fail boot if two roots resolve to the same `app_key`, or a root has no
      enabled owning module.
- [x] Fail boot if an enabled `ModuleKind::App` module has no
      `forge.app.<name>` root, or the root id differs from the derived key.
- [x] Unit tests for derivation and duplicate detection.

### Task 2 — Grants table and default policy

- [x] `forge-module-system` baseline (schema cutover release): `forge_user_apps
      (user_id, app_key, scope text not null, tenant_id text,
      created_at_unix_ms)` with CHECK
      `(scope='deployment' AND tenant_id IS NULL) OR
       (scope='tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')`
      and unique `(scope, tenant_id, user_id, app_key)` (nulls not distinct or
      partial uniques). Deployment grants are global; tenant grants bind to the
      MT1 membership tenant. No empty-string sentinel.
- [x] Seed default: existing users receive a `scope=deployment`
      `forge.app.platform` grant. Platform admins (`is_platform_admin`) need no
      rows; they resolve to all enabled apps in every tenant.
- [x] Grant APIs on the user surface: list/assign/remove applications for the
      effective tenant (platform operators may target a tenant or global);
      validate every `app_key` against `AppCatalog`; reject unknown or
      uncompiled apps.
- [x] Grant change revokes the user's sessions or bumps `perm_version` through
      the existing invalidation path.
- [x] Tenant disable keeps grant rows but blocks access through tenant status;
      tenant delete requires no grant rows (or cascades them) so grants never
      outlive a tenant.

### Task 3 — Session binding

- [x] `forge-auth` `SessionRecord`: add `app_key: Option<String>`; update the
      Postgres and Redis session stores and `ensure_schema`.
- [x] `auth.login` response: add
      `applications: [{app_key, title, icon, home_path}]` from `AppCatalog` ∩
      grants for the effective tenant. Keep the existing token/expires shape.
      Zero grants reject login with `no_app_granted`. Skip the business app
      flow entirely when the session is `TenantBinding::Global` (platform
      console only; ADR-031).
- [x] If `ui.multi_app.enabled` is false, bind by business grants: exactly one
      business grant binds it; zero business grants binds the platform
      application only when it is granted; more than one business grant fails
      login with an explicit configuration error. Platform grants do not count
      as business grants.
- [x] If the switch is true, one grant binds directly and multiple grants go to
      the picker.
- [x] New endpoints outside application scope: `GET /admin/apps` (granted
      applications), `POST /admin/session/app` (validate grant, **rotate
      session token**, Origin/Referer check, bind). Reject bind when the
      session is `Global` or the app is not granted for the effective tenant.
- [x] `/auth/me` includes the bound `app_key`.
- [x] Resolve the effective tenant from the MT1 session binding before grants;
      no request header is an authority. In `single` mode the tenant is
      `default`; in `multi` a missing binding is an error.
- [x] Application-scope middleware revalidates the bound `app_key` against the
      effective tenant on every request; a tenant switch that drops the grant
      returns `app_selection_required`.
- [x] Session tests: bind, reject un-granted key, switch rotates session,
      Origin rejection, `Global` cannot bind business app, revoked grant
      invalid, tenant switch drops the binding.

### Task 4 — Menu filtering

- [x] `routes/system/menus.rs`: after RBAC filtering, keep only menus under the
      bound application root; retain structural ancestors. `is_platform_admin`
      may request another granted application explicitly.
- [x] Unbound session: `menus/tree` returns `403 app_selection_required`.
- [x] `MenuRecord.owner_id` becomes meaningful for app resolution (root id is
      the app key); do not add a second ownership column.
- [x] Tests: mall-bound tree contains 商城 and 分销 only; platform-bound tree
      contains platform modules; no cross-app leakage.

### Task 5 — Route scope

- [x] `RouteCatalog` (not the OpenAPI `RouteDoc`) gains a
      `METHOD path → owner ModuleId` map. Every module sets the owner when
      contributing admin routes; boot validation rejects an admin route without
      an owner.
- [x] Resource-backed routes inherit the owner from `AdminResourceSpec.owner`;
      boot asserts the route-map owner equals it. Custom routes declare the
      owner explicitly. There is one owner source, not two.
- [x] Host builds a prefix → application map from route catalog owners and
      descriptors (App → itself, Plugin → host, Platform → platform).
- [x] Mount an app-scope layer in `wiring/route_mount.rs`: a request whose bound
      application differs from the prefix application returns
      `403 app_scope_denied`. Global endpoints (auth, apps, session app, menus,
      openapi, health) are exempt by explicit allowlist.
- [x] Tests: a mall-bound session calling a crm route is rejected; a platform
      admin endpoint stays reachable; a plugin route inherits the mall scope.

### Task 6 — Settings consumption

- [x] MT2 ships `forge-module-settings` and the single `forge_settings` surface;
      this wave does not create a settings module, table, route or cache.
- [x] Register `ui.multi_app.enabled` (bool, deployment scope, default false)
      in the MT2 key registry; W3 only reads it.
- [x] Login and menus read through `SettingsService::bool(key,
      effective_tenant)`; no direct SQL or cache access.
- [x] Tests: toggle off/on changes login behavior; an unregistered key is
      rejected by MT2; `/admin/params` and `system.param.*` are gone.
- [x] Docs point at `/admin/settings`, never `/admin/params`.

### Task 7 — Frontend

- [x] Login (`app/routes/login.tsx`, `finishAfterSession`): if
      `applications.length > 1`, navigate to `/select-app`; otherwise finish.
- [x] New `/select-app` route (authenticated, outside application scope): list
      granted applications with title/icon; pick calls
      `POST /admin/session/app`, then navigate to that application's
      `home_path`.
- [x] `POST /admin/session/app` and grant mutations validate same-origin
      (`Origin`/`Referer` against the admin origin) in addition to the session
      cookie; reject cross-site requests. Rebind rotates the session token.
- [x] App switcher in the layout (copy the `TenantSwitcher` pattern): lists
      granted apps, rebinds the session, clears the menu cache and refetches.
      Hidden when the session is `Global`.
- [x] When the tenant context changes, revalidate the bound application; if it
      is not granted in the new tenant, show the app picker for that tenant.
      Menu cache keys include both `tenant` and `app_key`.
- [x] Menu cache key includes `app_key`; `403 app_selection_required` from any
      API redirects to `/select-app`.
- [x] Deep links: `?app=<key>` is honoured when granted; a bound-session
      mismatch redirects to the picker instead of silently switching.
- [x] User management page: application assignment checkboxes with "需要：宿主"
      disabled state for apps whose host is not enabled (plugins are not apps).
- [x] Register the new pages in `runtime/page-archetypes.ts`.

### Task 8 — Acceptance

- [x] Single granted app: login goes straight in; no picker.
- [x] Multiple grants: picker appears; each choice shows only its menus.
- [x] Cross-app API call returns `403 app_scope_denied`.
- [x] Removing a grant invalidates the session and returns the user to the
      picker.
- [x] `ui.multi_app.enabled=false` with multiple grants fails login loudly.
- [x] `is_platform_admin` sees every enabled application.
- [x] Platform operator switches tenant; an app without a grant in the new
      tenant triggers the picker; a global grant keeps the binding.
- [x] `cargo test -p forge-module-system -p forge-auth -p forge-admin-server`
- [x] `powershell -File scripts/check-standards.ps1`
- [x] `node scripts/check-admin-frontends.mjs`

## Risks

- Session schema changes affect Postgres and Redis stores; both must migrate in
  one change or sessions fail closed. Existing sessions are invalidated by the
  schema change; record the forced re-login in `UPGRADING.md`.
- App-scope middleware must not block health, login, `/auth/me`, `/admin/apps`
  or `/admin/session/app`; keep the allowlist explicit and tested.
- Existing users default to platform only; document the operator step to grant
  business apps. Zero-grant users are rejected at login.
- Tenant context is the MT1 session binding, not a header. Resolve grants as
  `deployment-scope rows ∪ tenant-scope rows for the bound tenant`; do not
  collapse the two with an empty-string sentinel.
- MT2 deletes `forge_params`, `/admin/params` and `system.param.*`; do not keep
  a compatibility table, route or code alias.
- W3 must not write the settings table directly; it reads the MT2 service so the
  settings cache revision stays correct.
- Session binding and grant writes are cookie-authenticated; add Origin checks
  or reuse the existing admin write policy, and rotate the session token on
  bind. Do not ship a cross-site bind or a `Global + business app` state. 
- `home_path` must point inside the application subtree; a root with no visible
  leaf fails boot rather than falling back to `/dashboard`.
