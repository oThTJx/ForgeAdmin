# ADR-031: Foundational multi-tenancy as a mandatory dimension

Status: Accepted (2026-12-16)
Date: 2026-12-14

**Amended 2026-12-16:** identity domains and RBAC scoping are explicit
([product scope design](../superpowers/specs/2026-12-16-product-scope-and-domains-design.md)):

- **Identity domain** = `tenant` (holds tenant memberships) or `platform`
  (holds none). The platform domain never enters a tenant; tenant is a list
  filter (`tenant_id`) on platform pages, audited on read.
- Runtime tenant switching exists only for tenant-domain users with several
  memberships; it clears the product binding. The platform domain cannot switch.
- `is_platform_admin` is replaced by `is_super_admin` (the only root wildcard).
  Platform-domain RBAC (roles, memberships, permission materialization) is one
  implementation with `scope = deployment | tenant`; deployment roles are never
  `builtin`.
- Tenant self-service still uses the same RBAC: tenant roles carry the
  tenant-admin menus, and platform-only menus are rejected at save time.

**Amended 2026-12-17 (role productization):** tenant administration and the role
carrier are product-derived
([design](../superpowers/specs/2026-12-16-role-productization-design.md)):

- A **tenant administrator** is an ordinary tenant member (a
  `forge_user_tenants` row) holding the tenant system role
  `{tenant}:sys:{product}` of every product the tenant is assigned. The platform
  console names them with `admin_user_ids` (multi-select); a tenant is created
  with at least one administrator, and a create or an edit that names none is
  refused with `tenant_admin_required`. A super-administrator account is refused
  (`platform_admin_membership_exclusive` — the platform domain holds no
  membership). Removal strips exactly those system roles and keeps the member's
  business roles. The list projection, the product-change reconciliation and the
  guard share one holder predicate, so a disabled membership still counts as a
  holder.
- Tenant create issues **only** product-derived system roles. No role template
  is cloned: `forge_role_templates` (no `builtin` column) is a non-assignable
  blueprint shelf. Unassigning a product deletes the tenant's system role and
  the operator-authored business roles of that product (`tenant.product.remove`
  audit) and revokes the affected sessions.
- `builtin` is removed from `forge_roles` and `forge_role_templates`. The only
  wildcard is the `is_super_admin` account flag, and the
  last-super-administrator guard counts that flag only; no role row grants `*`.
  The second-tenant sample account (`tenant_b_admin`) is role-less and holds no
  wildcard: its authority arrives only when a product system role is granted.
- The session carries `tenant + product`; there is no `app_key` binding (ADR-030
  amendment). A tenant switch clears the product binding.

## Context

Tenancy exists in Forge but is opt-in and uneven:

- `FORGE_TENANT_MODE=off|required` (removed by this ADR) gates a tenant
  attribute and `tenant_id` row fields; `docs/ops/MULTI-TENANCY.md` explicitly
  calls the model row scope, not a SaaS tenant product.
- ADR-028 D5 keeps roles and menus deployment-global and rejects tenant-scoped
  roles.
- `forge_jobs`, `forge_job_runs`, `forge_job_schedules`, `forge_outbox`,
  `forge_audit`, `forge_notifications`, `forge_sessions`, `forge_login_logs`,
  and the messaging delivery/template/opt-out tables carry no tenant.
  `EventEnvelope` and `JobEnvelope` have no tenant. Storage object keys are
  `uploads/{uuid}` with no tenant segment.
- `read_tenant_scope_from_identity` historically invented a `SingleTenant`
  scope on a missing claim; that variant is removed — envelopes are
  `Tenant | Global` only, and `multi` fails closed.
- ADR-030 already assumes tenant-aware app grants and settings, but no
  membership or tenant-aware settings schema exists.

Operators need the tenant dimension to be a foundation: available and enforced
everywhere, even when a deployment runs a single tenant. "Here yes, there no"
is the failure mode this ADR removes.

This ADR prefers mature shared-schema SaaS practice (OWASP multi-tenant
guidance, AWS SaaS on Postgres, WorkOS RBAC patterns, MakerKit-style RLS) over
shortcuts that leave intentional debt for a later release. Stakeholder ideas
are inputs; when they conflict with isolation or operability, the stronger
practice wins, and the pre-1.0 baseline cutover is the place to refactor.

## Decision

### Engineering posture

- **Best practice over convenience.** Shared-table multi-tenancy without DB
  enforcement, empty-string sentinels, live cross-tenant role coupling, or
  dual authority paths are rejected even if they ship faster.
- **No intentional tech debt in the foundation cutover.** If a design needs a
  second migration wave to become correct, fold it into this cutover instead.
- **One authority per concern.** Membership, session binding, envelopes, and
  settings each have a single source of truth.

### Tenancy model

1. **Tenant is mandatory.** Every tenant-owned entity carries a real
   `tenant_id` (`text not null`, never empty). Global entities are an explicit
   allowlist of tables that omit `tenant_id` (tenant registry, menu
   definitions, module catalog, migration ledger, role templates). Do not
   overload `tenant_id = ''` as a “global” sentinel.
2. **Mode is `single | multi`.** `single` pins the reserved tenant `default`
   and still stamps/filters by tenant; `multi` resolves an effective tenant and
   fails closed when it is missing. The old `off|required` values are removed;
   no compatibility alias.
3. **Membership is the authority.** `forge_user_tenants` maps a user to a
   tenant with `role_ids`, `dept_id`, and status. `forge_users.attrs.tenant` is
   not an authority. Non-platform users need at least one active membership;
   multiple memberships produce a tenant picker. **Superseded 2026-12-17:**
   platform operators are `forge_users.is_super_admin` (renamed from
   `is_platform_admin`, not a permission string), hold **no** memberships, and
   may select a tenant context explicitly. The flag and memberships are mutually
   exclusive.
4. **Sessions carry `TenantBinding` and the product, never an app.** **Superseded
   2026-12-17:** persist the binding as an explicit discriminant (`Global` |
   `Tenant(id)`), not an empty `tenant_id`.
   `single` always binds `Tenant(default)`. `Global` is only for super
   administrators in `multi`, and may only reach a global-route allowlist.
   Calling a tenant-owned API under `Global` returns `403 tenant_required`. The
   session's business scope is one `product_id` (ADR-030 amendment), not an
   `app_key`; `POST /admin/session/tenant` and `POST /admin/session/product`
   rotate the session token and require Origin checks.
5. **RBAC is hybrid templates + tenant roles (WorkOS-style).**
   - `forge_role_templates` — platform blueprints only (no `tenant_id`).
   - `forge_roles` — **Superseded 2026-12-16:** always tenant-owned in this
     baseline, now domain-scoped (`scope = deployment | tenant`); a deployment
     role carries no tenant. Optional
     `source_template_id` for provenance.
   - Both store `menu_ids` + `data_scope` (+ `dept_ids`); **no** `permissions`
     column on role/template rows (ADR-028 D1/D2). Derived codes and scope
     attrs are materialized onto the **membership** (and session), not the role.
   - **Superseded 2026-12-17:** on tenant create, non-builtin blueprints were
     cloned into that tenant's `forge_roles`. Tenant create now issues only the
     product-derived system roles (`{tenant}:sys:{product}`), and blueprints are
     never cloned or assignable. The administrator identity is the tenant system
     role, bound when the platform console names the member in
     `admin_user_ids`. Memberships assign **tenant role ids only**, never
     template ids.
   - Platform wildcard authority is the `is_super_admin` flag only — not a
     membership holding `*` and not a role row (the `builtin` column is gone).
   - Menu definitions stay global; visibility = definitions ∩ role `menu_ids`
     ∩ the bound product's applications. Permission codes stay global.
   - `forge_users.permissions` is **not** removed: the account row keeps a
     materialized `permissions` cache because the framework reads it on every
     authenticated request. Roles and memberships are the source of truth;
     `authz_sync` re-materializes the account cache (and the membership cache)
     on every role, menu or membership change. This supersedes ADR-028 D5 and
     relocates D6 materialization onto memberships plus the account cache.
6. **Settings are a first-class Platform module.** `forge-module-settings`
   owns `forge_settings` with an explicit `scope` (`deployment | tenant`) and
   a CHECK: deployment rows have `tenant_id IS NULL`; tenant rows have a real
   `tenant_id`. Unique on `(scope, tenant_id, key)` with nulls-not-distinct
   (or equivalent partial uniques). Modules register keys via a fixed
   `SettingsKeyContribution` on `ModuleContributions` (`key` =
   `{owner}.{area}.{name}`, type, scope, default, group, `title_i18n`, …).
   Write ACL: `settings.deployment.write` vs `settings.tenant.write`. Writes
   audit. Revision authority is DB-backed for multi-replica hosts.
   `forge_params` was deleted in the cutover.
7. **Cross-cutting envelopes carry tenant.** `EventEnvelope` / `JobEnvelope`
   require `TenantScope::Tenant` or an explicit platform `Global`. Business
   modules cannot construct `Global`. Jobs, schedules, outbox, audit,
   notifications, messaging, storage, AI, and case-analysis propagate it.
8. **Storage is tenant-prefixed.** Object keys `tenant/{tenant_id}/...`;
   intents and signed URLs are tenant-checked.
9. **Isolation is dual-layer in this cutover.** Application filters remain
   mandatory, **and** Postgres RLS ships in the same baseline: `FORCE ROW
   LEVEL SECURITY` on tenant-owned tables; request/worker transactions set
   `app.tenant_id` with `set_config(..., true)` (transaction-local); the
   request DB role is neither superuser nor `BYPASSRLS`; migrations use a
   separate privileged role. Platform cross-tenant work uses an explicit
   audited path with a constrained role/policy, not silent bypass on the
   request path. Missing application `WHERE` must not leak rows.
10. **Baseline cutover, no ALTER migrations.** Pre-1.0 recreates the database;
    tenant columns, role-template split, settings scope model, and RLS policies
    fold into host/module baselines. `docs/UPGRADING.md` records the break.
11. **Tenant UI is mode × actor projection.** Schema and enforcement never
    change. `single` hides tenant controls and stamps `default`; `multi` shows
    controls only to super administrators. Hiding is presentation, never authz.
12. **Store APIs take a concrete tenant for tenant-owned data.** No
    `Option<TenantId>` “maybe filter” on tenant stores; platform-global
    operations use separate APIs over allowlisted tables.
13. **Tenant-scoped credentials and channels.** API keys use the same
    scope + nullable-tenant model and authenticate into a `TenantBinding`.
    Tenant keys stay inside the issuer’s tenant and can never exceed the
    issuer’s membership; deployment keys are platform-admin only and reach the
    `Global` allowlist. Realtime WebSocket subscriptions are keyed by
    `(user, TenantBinding)` and re-subscribe on tenant switch. Any search or
    index surface filters by tenant; cross-tenant result sets are forbidden.

### Application grants (consumed by ADR-030)

**Removed 2026-12-17:** `forge_user_apps` and its scope model are deleted; the
product is the session scope and the entry set derives from role `product_id`
(ADR-030 amendment, role productization design).

## Consequences

- Roles become tenant-owned rows (product system roles and in-product business
  roles — **2026-12-17:** no template clones); editing a blueprint does not
  silently rewrite every tenant's live grants.
- Login selects tenant before product; `Global` stays on the platform console
  path.
- Shared-schema isolation is enforced in the database as well as the app,
  matching mainstream Postgres SaaS practice.
- Empty-string “global tenant” hacks are gone; scope + null / separate template
  tables make invariants checkable.
- ADR-030 consumes this model; W3 depends on MT1/MT2; W2 depends on MT3
  envelopes (and benefits from RLS already present).
- Metrics stay free of a global tenant label except bounded platform
  dashboards.

## References

- Design: `docs/superpowers/specs/2026-12-14-multi-tenancy-foundation-design.md`
- ADR-028 (D5 superseded), ADR-030, ADR-022
- OWASP Multi-Tenant Security Cheat Sheet
- AWS: PostgreSQL data access patterns for SaaS
- WorkOS: multi-tenant RBAC / SaaS tenancy guides
- MakerKit / common shared-schema + RLS patterns
- `docs/ops/MULTI-TENANCY.md` (rewritten in MT4)
