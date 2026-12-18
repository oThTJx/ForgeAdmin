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

**Amended 2026-12-17 (single-mode platform binding):** platform principals (no
membership) bind `Global` in both `single` and `multi`. Previously `single`
forced `Tenant(default)` for every login, which made
`require_platform_domain` reject the seeded super admin on deployment-console
routes such as `/admin/tenants`. Single-mode data access still stamps the
reserved `default` tenant via `actor_access`.

**Superseded 2026-12-17 (control-plane / tenant RBAC reset):** the role
productization model (product-scoped roles, `forge_roles.product_id`, and
per-product `sys:{product}` / `{tenant}:sys:{product}` derivation) is removed.
See [control-plane / dual-scope RBAC design](../superpowers/specs/2026-12-17-control-plane-tenant-rbac-design.md)
and the amendment below:

- Roles are deployment- or tenant-scoped with no product binding; each tenant
  has a built-in Owner role (runtime-computed shell ceiling). Tenant create and
  platform invites use `owner_email` + activation tickets/outbox; an existing
  deployment principal is reused for deployment roles and refused as a tenant
  Owner.
- `forge_roles.product_id` and the derived system roles are deleted outright
  (fresh database reset; no compatibility rows/columns).

## Amendment 2026-12-18: TenantProduct instance dimension

See [TenantProduct instance scoping design](../superpowers/specs/2026-12-18-tenant-product-scoping-design.md):

- Tenant product entitlement is materialized as stable
  `forge_tenant_product_instances` rows (`tenant_product_id = {tenant}:{product}`,
  soft-uninstall on unassign); business data and product-level configuration are
  keyed by that instance while identity/tenant assets stay tenant-level.
- Config scopes are `deployment | tenant | tenant_product` with no implicit
  cross-scope fallback. `forge_settings.scope` and Hosted config `data_scope`
  both support the three branches; `tenant_product` requires a product shell
  pinned to the session instance.
- Product business tables carry `tenant_product_id NOT NULL` defaulting from
  `current_setting('app.tenant_product_id', true)` and RLS requires exact
  tenant + product context; platform pools cannot read tenant product data.
- `SessionRecord`, `CurrentUser`, task-local context, `PgDatabase` GUC, events,
  outbox and jobs carry the product instance; product-shell sessions require it,
  other shells forbid it.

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
   definitions, module catalog, migration ledger). Do not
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
   Platform principals (no membership) bind `Global` in both modes so the
   deployment-console domain gate works; tenant-domain users in `single` bind
   `Tenant(default)`. `Global` may only reach a global-route allowlist; single
   mode still stamps/filters the reserved `default` tenant via `actor_access`.
   Calling a tenant-owned API under `Global` returns `403 tenant_required`. The
   session's business scope is one `product_id` (ADR-030 amendment), not an
   `app_key`; `POST /admin/session/tenant` and `POST /admin/session/product`
   rotate the session token and require Origin checks.
5. **RBAC is one domain-scoped role model.** **Amended 2026-12-17:** the
   template arm and `forge_role_templates` are deleted — there is no blueprint
   shelf, no template CRUD route and no `source_template_id` provenance.
   - `forge_roles` — **Superseded 2026-12-16:** always tenant-owned in this
     baseline, now domain-scoped (`scope = deployment | tenant`); a deployment
     role carries no tenant.
   - Roles store `menu_ids` + `data_scope` (+ `dept_ids`); **no** `permissions`
     column on role rows (ADR-028 D1/D2). Derived codes and scope
     attrs are materialized onto the **membership** (and session), not the role.
   - **Superseded 2026-12-17:** on tenant create, non-builtin blueprints were
     cloned into that tenant's `forge_roles`. Tenant create now issues only the
     product-derived system roles (`{tenant}:sys:{product}`); no blueprint
     exists to clone or assign. The administrator identity is the tenant system
     role, bound when the platform console names the member in
     `admin_user_ids`. Memberships assign **role ids only**.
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
    tenant columns, the identity-domain split, settings scope model, and RLS
    policies fold into host/module baselines. `docs/UPGRADING.md` records the
    break.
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
session carries `scope` / `identity_domain` / `product_id` and product entry
derives from `can_enter(role grants ∩ product capability menus)` (control-plane
RBAC design).

## Consequences

- Roles become tenant-owned rows (product system roles and in-product business
  roles); the blueprint shelf is gone, so no shared row can silently rewrite a
  tenant's live grants.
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

## Amendment 2026-12-17: users, activation, and dual-scope data

- Users are global identities with mutually exclusive deployment and tenant
  memberships; an existing deployment principal (or super admin) is reused for
  deployment roles and never accepted as a tenant Owner. A user may hold at
  most one tenant membership.
- `forge_users.email` is nullable, normalized (trim + lowercase) and uniquely
  indexed where present. Login matches exact username first, then normalized
  email; multiple email matches refuse login (`identifier_ambiguous`).
- Tenant creation and platform invites use `owner_email` + activation outbox
  tickets (hashed, TTL, one-time, resend revokes the prior ticket). Accounts
  pending activation cannot use admin APIs until they set a password. Tenant
  creation accepts deployment-file attachments only; failed validation writes
  nothing and the outbox event is emitted after the provisioning writes.
- `system_channel.*` settings are deployment/control-only (SMTP/SMS), secrets
  encrypted at rest and masked in responses; strip SKUs read the documented
  `FORGE_SYSTEM_*` env fallback. Business capability connections use explicit
  `data_scope` = `deployment` (platform self-use), `tenant` (Hosted feature) or
  `tenant_product` (product-instance config, pinned to the session instance)
  with no cross-scope fallback; see
  [2026-12-18 TenantProduct scoping](../superpowers/specs/2026-12-18-tenant-product-scoping-design.md).

## References

- Design: `docs/superpowers/specs/2026-12-14-multi-tenancy-foundation-design.md`
- ADR-028 (D5 superseded), ADR-030, ADR-022
- OWASP Multi-Tenant Security Cheat Sheet
- AWS: PostgreSQL data access patterns for SaaS
- WorkOS: multi-tenant RBAC / SaaS tenancy guides
- MakerKit / common shared-schema + RLS patterns
- `docs/ops/MULTI-TENANCY.md` (rewritten in MT4)
