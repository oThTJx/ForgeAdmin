---
audience: operator
status: active
title: Multi-tenancy operator guide
---

# Multi-tenancy operator guide

Forge treats tenancy as **foundational infrastructure**, not an optional
product switch. Single-tenant deployments still stamp and filter by the
reserved `default` tenant; multi-tenant deployments resolve an effective tenant
and fail closed when it is missing. Decisions live in
[ADR-031](../ADR/031-foundational-multi-tenancy.md) and
[ADR-030](../ADR/030-module-kind-and-app-scope.md).

## Runtime model

| Concept | Behavior |
|---------|----------|
| Mode | `FORGE_TENANT_MODE=single` (default) or `multi`. Legacy `off\|required` is rejected at boot. |
| Tenant id | 1–64 lowercase ASCII letters/digits/`-`/`_` (`validate_tenant_id`). Never an empty-string sentinel for “global”. |
| Membership | `forge_user_tenants` maps user → tenant with `role_ids`, `dept_id`, status. It is the authority; `forge_users.attrs.tenant` is not. |
| Super administrator | `forge_users.is_super_admin` (the only wildcard source); holds no membership in `multi` and may select a tenant context (`Global`). |
| Session | `forge_sessions.binding_kind` + `tenant_id` (`tenant` \| `global`) plus the bound `product_id` and stable `tenant_product_id` (required for `product` shells). Login in `single` binds `default`. There is no application binding. |
| Product entry | Candidates are the `product_id` of the active roles the bound membership lists, intersected with the catalog (tenant domain: ∩ the tenant's assigned products). Super administrator: whole catalog. None → `no_product_granted`; several → `product_selection_required` until `POST /admin/session/product` binds one. |
| Menu / route scope | The bound product's applications (explicit product menu ceiling + Hosted features). Role `menu_ids` / permission codes narrow it inside the product; route scope is the same application union (`product_scope_denied` outside it). |
| Product instance | Assigning a product to a tenant creates a stable `forge_tenant_product_instances` row (`tenant_product_id = {tenant_id}:{product_id}`). Unassigning soft-uninstalls it and keeps its data/config; reassigning reactivates the same id. In `multi`, each tenant must carry at least one active product from the DB catalog (`product_required`); `apps/forge-admin/products.toml` seeds the catalog and the database is the runtime authority. |
| RBAC | Roles are deployment- or tenant-scoped with no product binding; each tenant has a built-in Owner role (runtime-computed shell ceiling) and in-product business roles whose menus stay within the product ceiling. Deployment roles never grant capability menus. |
| Tenant administrator | An ordinary tenant member holding the tenant system role of every assigned product. Chosen with `admin_user_ids` (multi-select); a tenant is created with at least one, and a create or edit naming none is refused (`tenant_admin_required`). |
| Settings / configuration | One `forge-settings` surface plus Hosted config tables use three explicit scopes: `deployment` (Platform, no tenant), `tenant` (real `tenant_id`), `tenant_product` (real `tenant_id` + pinned `tenant_product_id`). No cross-scope fallback. |

The **effective tenant** flows through a trusted task-local `TenantContext`
(`forge_kernel::core::with_tenant`), set by the admin session middleware, the
member Bearer middleware, and the job worker. Headers and payloads never
override it.

## Request and worker boundaries

| Path | Tenant context |
|------|----------------|
| Admin routes (`/admin/*`) | session binding (`Tenant` or platform `Global`) |
| Member routes (`/member/*`, CMS member reads) | `MemberPrincipal.tenant_id`; product-scoped routes require `X-Forge-Tenant-Product` validated as an active instance of that tenant and set tenant + product context. Tenant identity/inbox routes (`/member/auth/*`, `/member/messages*`, `/member/messaging/preferences`) are tenant-level. |
| Public product routes (`/content/*` CMS reads) | `X-Forge-Tenant-Product` required and validated; no global tenant-less content |
| Outbox relay / schedule ticker | `Global` (claim across tenants; each envelope/job carries its own tenant) |
| Job claim / completion / lease heartbeat | `Global`; the handler itself is invoked under the envelope’s tenant |
| Migrations, RLS install, seeds, provider boot | `Global` (schema and deployment rows) |
| Payment webhooks | tenant resolved from the in-memory binding, then handled under that tenant |
| Logout, tokens, password login | no context (identity tables are the resolution boundary) |

## Database enforcement (RLS)

Two layers, both mandatory:

1. **Application filters** in every store/AdminResource (`WHERE tenant_id = …`).
2. **Postgres RLS** installed after migrations by
   `apps/forge-admin/server/src/database/rls/mod.rs`.

`PgDatabase` keeps one lazy pool per tenant + product context (plus
`__platform__` and `__no_tenant__`). `after_connect` sets `app.tenant_id`,
`app.tenant_product_id` (`''` when unbound) and `app.platform`; RLS policies
read those settings, so a missing `WHERE` cannot leak rows. Pools are
created on first use and recycled by `FORGE_DB_IDLE_TIMEOUT_SECS` /
`FORGE_DB_MAX_LIFETIME_SECS`; size them with `FORGE_DB_MAX_CONNECTIONS` and
budget the deployment-wide connection ceiling (per-tenant pool × active
tenants), not just one pool.

Every `public` table with a `tenant_id` column gets `ENABLE` + `FORCE ROW LEVEL
SECURITY` and four policies:

| Command | Rule |
|---------|------|
| SELECT (three-scope config / `data_scope`, or `scope` on `forge_settings`) | platform → `deployment` only; tenant shell → `tenant` + matching `tenant_id`; product shell → `tenant_product` + matching `tenant_id` and non-empty `tenant_product_id` |
| SELECT (product business data) | matching `tenant_id` + non-empty matching `tenant_product_id`; platform pool denied |
| SELECT (legacy / no `data_scope`) | platform, own tenant, or deployment rows (`tenant_id IS NULL`) **only on shared tables** |
| INSERT | platform/deployment or own tenant/product scope (never deployment rows from a tenant pool); product business rows require both tenant + product GUCs; audit may insert deployment from the no-tenant boundary |
| UPDATE | same visibility as SELECT; `WITH CHECK` never lets a tenant write a deployment row |
| DELETE | same visibility as SELECT |

Shared tables (`tenant_id IS NULL` means “deployment-wide read”, no dual-shell
column): `forge_ai_route`, `forge_ai_route_target`, `forge_kb_docs`. Product
business tables (mall/cms/crm/distribution/payment attempts/ai invocation)
never share rows across products; `forge_settings` uses its explicit `scope`
column. Dual-scope tables
(`forge_depts`, `forge_dict_*`, `forge_files`, `forge_notifications`,
`forge_audit`, …) never share deployment rows with tenant pools, and the
platform pool never lists foreign tenant rows by default. Public
login/registration may **insert** a deployment audit row from the no-tenant
boundary, but tenants cannot read those rows.

A **classification gate** runs at boot: any tenant-owned table that is not
enforced and not on the explicit exemption list aborts startup. Add the table to
`TENANT_RLS_EXEMPT` with a reason when it truly sits on the tenant-resolution
boundary; never silence the gate.

### Exempt tables (resolution boundaries)

| Table | Why |
|-------|-----|
| `forge_sessions`, `forge_login_logs` | token/login lookup precedes tenant binding |
| `forge_user_tenants`, `forge_roles` | login resolves memberships and materializes permissions across tenants |
| `forge_api_keys` | key authentication precedes binding |
| `forge_members`, `forge_member_sessions`, `forge_member_social_binds` | member Bearer resolution precedes context |
| `forge_outbox`, `forge_jobs`, `forge_jobs_dead` | relay/queue claim and settlement run `Global`; envelopes carry tenant + product scope |
| `forge_file_upload_intents` | public signed upload token resolves the intent first |
| `forge_verification_*`, `forge_integration_*`, `integration_*` | public webhook/verification config on the unauthenticated boundary |

### Database role

RLS is only effective when the **request/worker role is neither superuser nor
`BYPASSRLS`**. Run migrations with a privileged role, then serve with a limited
role. The host logs a warning at boot when the connected role bypasses RLS.

Existing databases from the pre-baseline schema must be recreated; there is no
`ALTER` replay path (see [`docs/UPGRADING.md`](../UPGRADING.md)).

## Data plane coverage

- **Jobs**: `forge_jobs` / `forge_jobs_dead` carry `tenant_scope` + `tenant_id` +
  optional `tenant_product_id`; claims and settlements run `Global`, handlers
  run tenant + product scoped.
  `forge_job_runs` records the envelope tenant so run listings are filtered by
  RLS (platform runs stay platform-only).
- **Schedules**: stored with the enqueuing principal; tenant admins may only
  list/get/delete their own schedules, and saving a mismatched tenant fails.
- **Outbox**: `tenant_scope` + `tenant_id` + optional `tenant_product_id` are
  persisted and restored.
- **Audit**: rows are tenanted on write; tenant reads exclude platform rows.
- **Notifications**: every row is tenant-stamped and filtered by recipient
  tenant.
- **Storage**: object keys are `tenant/{tenant_id}/uploads/...`; intents and
  signed URLs are tenant-checked.
- **Saved views**: `forge_saved_views.tenant_id` comes from the request context;
  list/get/upsert/delete never cross tenants.
- **Messaging**: realtime subscriptions are keyed by `(user, TenantBinding)` and
  re-subscribe on tenant switch.
- **AI**: invocations, attempts, media jobs, budget policies/ledger, usage
  rollups, routes and targets are stamped from context. Routes/targets use nullable tenant ids
  (`NULL` = deployment route, real id = tenant override) and are read as shared
  deployment config under RLS. A tenant request may not record an invocation
  for another (or no) tenant.

## UI projection (never authz)

| Mode / actor | Shell |
|--------------|-------|
| `single` | no tenant column, form, or switcher; new rows are stamped `default` |
| `multi`, tenant member | own tenant only; tenant controls hidden |
| `multi`, super administrator | tenant switcher; tenant picker after login when memberships are multiple, product picker when products are multiple |

The underlying schema and enforcement never change with the UI. Hiding a control
is presentation; the API still enforces scope.

## Operating checklist

1. Choose mode. `single` is safe for existing single-org installs; `multi`
   requires memberships for every non-platform user.
2. Provision tenants through **System → Tenants**. In `multi`, creating a tenant
   requires at least one product; it derives the tenant system role of every
   assigned product, seeds the tenant root department and issues no other role
   row. Name the administrators (`admin_user_ids`, multi-select): each becomes
   an ordinary member holding the tenant system roles.
3. Assign memberships (tenant role ids only). Members inside a product get that
   product's business roles; there is no application grant to assign.
4. Run the host as a non-superuser, non-`BYPASSRLS` role; boot applies
   migrations and then the RLS installer.
5. Verify:
   ```powershell
   cargo test -p forge-admin-server --lib database::
   cargo test -p forge-module-system --lib
   cargo test -p forge-module-settings
   ```
   With Postgres available, boot once and confirm the log line
   `request DB role bypasses RLS` is **absent**; a table missing policies fails
   startup with `tenant-owned tables without row-level security: …`.
6. Troubleshoot denials as `tenant_mismatch` / empty results, not as “missing
   data”: check the request’s session binding, the table’s exemption status, and
   whether the operation belongs on the platform (`Global`) path.

## Samples and evidence

Two-tenant sample (`FORGE_SEED_SAMPLES=1`): `admin` → `default` (super
administrator), `tenant_b_admin` → `tenant-b`, each with its own root
department and tenant membership (roles come from product assignment, and the
sample tenant carries none; `tenant_b_admin` holds no wildcard — `*` is the
`is_super_admin` flag only). Integration evidence (soft-skips without Postgres):

```powershell
$env:FORGE_DATABASE_URL = "postgres://…"
cargo test -p forge-admin-server --test tenant_required_sample -- --nocapture
```

Unit evidence: `database::rls` gate tests, system tenant-scope tests, apps
binding tests, auth middleware tests, jobs tenant envelopes.

## Explicit non-goals

- Billing / seat quotas
- Automatic schema sharding or schema-per-tenant
- A separate cross-tenant operator profile (platform admin covers it)
