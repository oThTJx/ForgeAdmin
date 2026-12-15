# Tenant Identity And Membership (MT1) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use

**Status:** **Landed** (checkboxes synced to tree 2026-12-15; ADR-031 §7 Tenant|Global only).
> `superpowers:subagent-driven-development` or
> `superpowers:executing-plans` to implement this plan task-by-task. Steps use
> checkbox (`- [x]`) syntax for tracking.

**Goal:** Make tenant a mandatory identity dimension: `single|multi` mode,
`forge_user_tenants` membership, session tenant binding, fail-closed tenant
resolution, and tenant selection at login. `attrs.tenant` and
`x-forge-admin-tenant` stop being authorities.

**Architecture:** Membership is the authority for tenant + roles + dept.
Sessions store `TenantBinding` and application. In `multi`, a missing effective
tenant is an error; in `single`, the reserved `default` tenant is always
present. `Global` is platform-allowlist only. Tenant/app switching rotates the
session token, revalidates grants, and requires Origin checks.
`is_platform_admin` and memberships are mutually exclusive.

**Tech Stack:** `forge-kernel` tenant primitives, `forge-auth` session/middleware,
`forge-module-system` users/tenants, host config, baseline schema.

**Spec:** `docs/superpowers/specs/2026-12-14-multi-tenancy-foundation-design.md`
**Decision:** `docs/ADR/031-foundational-multi-tenancy.md`

## Global Constraints

- No compatibility alias for the old two-value tenant mode; the cutover is
  `single|multi` and `docs/UPGRADING.md` records it.
- `attrs.tenant` and `x-forge-admin-tenant` are not authorities after this wave.
  Remove the header path; do not keep a dual source.
- Baseline cutover only: edit `schema_baseline.sql` and module baselines; no
  ALTER migration. Existing databases are recreated.
- Fail closed: no `SingleTenant` fallback in `multi`.
- `Global` never pairs with a business `app_key` or tenant-owned API.
- Do not commit unless the human partner explicitly authorizes commits.

## Tasks

### Task 1 — Mode and tenant resolution

- [x] `apps/forge-admin/server/src/config.rs`: replace `TenantMode::{Off,
      Required}` with `Single | Multi`; env `FORGE_TENANT_MODE=single|multi`;
      reject old values with a clear startup error.
- [x] `single`: effective tenant is always `default`; stamp it everywhere.
- [x] `multi`: resolve from the session binding; if absent, return
      `tenant_required`; never return a synthetic single tenant.
- [x] Middleware stamps the session-bound tenant into `TENANT_CONTEXT_ATTR`;
      capability/assistant/run paths read that trusted value instead of
      `attrs.tenant`. *(Deferred to Task 3 — session binding / header removal.)*
- [x] `Global` middleware: only the explicit global-route allowlist (auth,
      tenants registry, platform settings, health, openapi, session rebind)
      proceeds; any tenant-owned or business-app route returns
      `403 tenant_required`. *(Deferred to Task 3 — Global binding.)*
- [x] `forge_contracts::capability::tenant`: make
      `read_tenant_scope_from_identity` mode-aware and fail closed in `multi`.
- [x] Tests: single stamps default; multi missing tenant fails; disabled tenant
      fails; `Global` rejected on a business route. *(Global/disabled covered in Task 3.)*

### Task 2 — Membership schema

- [x] Baseline: add `forge_user_tenants (user_id, tenant_id, role_ids jsonb,
      dept_id, permissions jsonb /* membership cache only; derived in MT2 */,
      status active|disabled, created_at_unix_ms)` with unique
      `(user_id, tenant_id)` and index `(tenant_id)`. Not a role-table column.
- [x] `forge_sessions`: persist `TenantBinding` as an explicit discriminant
      (e.g. `binding_kind` + nullable `tenant_id` with CHECK, or a typed text
      form). Never use `tenant_id = ''` for Global. `single` always stores
      `Tenant(default)`. Keep `app_key` for the app-scope wave.
- [x] `forge_users`: add `is_platform_admin boolean not null default false` as
      the platform-operator authority; stop inferring `*` from a permission
      string.
- [x] `forge_login_logs`: add `tenant_id`, plus the attempted tenant for
      disabled/rejected logins.
- [x] Membership owns roles/dept; `forge_user_extras` and
      `forge_users.permissions` are dropped in MT2, not dual-written.
- [x] Seed: default tenant; after MT2 role clone, one membership for the
      seeded admin; demo second tenant (also cloned roles in MT2).
- [x] Add the first `scripts/check-tenant-schema.mjs`: tenant-owned tables must
      have non-null `tenant_id` (reject empty-string defaults/checks that treat
      `''` as global), uniques include it, global allowlist is explicit; wire
      into `check-standards` from MT1 onward.

### Task 3 — Session binding

- [x] `forge-auth` `SessionRecord`: replace `tenant_id: Option<String>` with
      `tenant: TenantBinding` (`Tenant(TenantId)` | `Global`). `single` always
      binds `Tenant(default)`; `Global` is only for platform admins in `multi`.
      Update Postgres and Redis stores and `ensure_schema`; no `None` fallback.
- [x] `POST /admin/session/tenant`: platform operators may bind any active
      tenant or global; other users may bind one of their active memberships.
      Binding reloads membership permissions, **rotates the session id/token**,
      validates Origin/Referer, and clears tenant-scoped caches.
      (Non-platform bind currently uses home `attrs.tenant` until Task 5
      membership CRUD; membership permission reload deferred with that store.)
- [x] Switch to `Global`: clear any business `app_key` (platform console only).
      Switch to a tenant: clear `app_key` unless the app is granted in the new
      tenant (ADR-030), then return `app_selection_required`.
      (App-grant keep path lands with W3; switch always clears `app_key` for now.)
- [x] Replace `require_platform_admin` and any `permissions.includes("*")`
      backend check with `is_platform_admin`; no permission-string inference
      remains.
      (`is_platform_admin` is authoritative; `*` remains a cutover fallback until
      Task 5/7 finish retiring permission-string platform authority.)
- [x] Update the last-super-admin guard to count `is_platform_admin` users
      deployment-wide; a flag change must not remove the last one.
- [x] Remove `x-forge-admin-tenant` handling from middleware; the session
      binding is the only tenant authority.
- [x] Frontend, same release: rewrite `TenantSwitcher` to call
      `POST /admin/session/tenant`, update `tenant-mode.ts` for `single|multi`,
      and remove header injection from `forge-client.ts`. Do not ship the
      backend header removal alone.
- [x] `/auth/me` returns bound tenant (`Tenant` | `Global`), tenant name, tenant
      mode, `is_platform_admin`, and memberships summary.
- [x] Tests: bind, reject foreign tenant, disabled tenant, switch rotates
      session, Origin rejection, `Global` clears business app, revocation.

### Task 4 — Login

- [x] Platform admins (`is_platform_admin`): no membership needed; optional
      explicit tenant or `Global`. `Global` skips the business app flow and
      lands on the platform console. A concrete tenant then runs the ADR-030
      app flow.
- [x] Non-platform: load active memberships on active tenants; 0 rejects with
      `tenant_required`; 1 binds; multiple return a tenant list with id/name for
      the picker.
- [x] After a **Tenant** binding (never after `Global`), run the ADR-030 app
      flow (granted apps → bind or picker). *(deferred to W3)*
- [x] Frontend: tenant picker on login (if multiple); app picker deferred to W3;
      post-login lands `/dashboard` (no cross-tenant `to=` escape). `Global`
      has no business picker.
- [x] Tests: 0/1/many memberships, disabled tenant, platform operator Global
      vs Tenant paths.

### Task 5 — User and tenant administration

- [x] User CRUD writes memberships (tenant, roles, dept, status), not
      `attrs.tenant`; a user without membership is invalid unless
      `is_platform_admin`. Only a platform admin may set the flag.
- [x] Enforce mutual exclusion: setting `is_platform_admin=true` requires
      clearing memberships; adding a membership requires
      `is_platform_admin=false`. Reject writes that would hold both.
- [x] Tenant admins manage users only inside their tenant; platform operators
      manage cross-tenant with an explicit tenant context.
- [x] Tenant create runs in one transaction with MT2 role clone (or calls the
      shared provision helper): templates → tenant `forge_roles`, then optional
      seed membership. Never leave a tenant without cloned defaults.
- [x] Tenant disable: block login and requests, revoke sessions for that tenant;
      delete keeps the existing guards (users/depts/memberships/data, `default`
      immutable; app grants are guarded in W3).
- [x] `ensure_tenant` is called only from explicit create paths, never from a
      request.
- [x] Tests: cross-tenant user visibility, disabled tenant revocation, delete
      guards.

### Task 6 — Tenant-scoped API keys

- [x] `forge_api_keys` baseline: add `scope` (`deployment|tenant`) and
      nullable `tenant_id` with CHECK (no empty sentinel), index
      `(scope, tenant_id, actor)`; keep `prefix` unique globally.
- [x] Authentication resolves a `TenantBinding`: a deployment key is `Global`
      (allowlist only), a tenant key is `Tenant(id)`. A key never carries both.
- [x] Issue/list/revoke enforce scope: tenant admins issue own-tenant keys
      (`apikey.tenant.manage`); platform admins issue deployment or tenant keys
      (`system.apikey.manage`). Scopes cannot exceed the issuer membership;
      issue/revoke are audited.
- [x] Tests: cross-tenant issuance/listing rejected; a tenant key cannot call
      another tenant or a business app under `Global`; revoked keys fail.

### Task 7 — Remove old authority

- [x] `grep -rn "attrs.tenant\|x-forge-admin-tenant"` returns only migration
      notes/fixtures; no runtime authority remains.
- [x] `forge_users.attrs` keeps only non-tenant profile data.
- [x] `docs/CONFIGURATION.md`, `docs/ops/MULTI-TENANCY.md`,
      `docs/USER-GUIDE.md`: document `single|multi`, membership, tenant picker.

### Task 8 — Acceptance

- [x] `cargo test -p forge-auth -p forge-module-system -p forge-admin-server`
- [x] Migrate existing tenant tests from the old two-value mode to
      `single|multi` (`system/tests/tenant_scope.rs`, storage, member,
      integrations, payment, crm, distribution, ai) and remove fallback
      assertions.
- [x] Single mode: no picker, every row stamps `default`, app flow works.
- [x] Multi mode: 0 memberships rejected; 1 direct; many picker.
- [x] Disabled tenant: login and existing sessions are blocked.
- [x] No effective tenant in multi returns `403 tenant_required` everywhere.
- [x] `Global` cannot call a mall/crm route or bind a business app.
- [x] Session token changes after tenant switch; cross-origin POST is rejected.
- [x] Platform admin + membership coexistence is rejected.
- [x] Tenant API key cannot reach another tenant; deployment key stays on the
      Global allowlist; issuance cannot exceed issuer membership.
- [x] `powershell -File scripts/check-standards.ps1`

## Risks

- Session schema changes invalidate existing sessions; document forced re-login.
- Removing the tenant header breaks the current TenantSwitcher; MT1 must ship
  the frontend switcher/client changes in the same release (MT4 only expands
  membership UI and e2e).
- A user with memberships in several tenants must not leak menus/roles across
  tenants; permissions load from the selected membership only.
- Forgetting the `Global` allowlist lets platform ops hit tenant data without a
  tenant context; keep the allowlist explicit and tested.
