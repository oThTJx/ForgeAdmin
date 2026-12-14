# Multi-tenancy product path

Forge today ships **department row scope** as the default isolation model, not a
full SaaS tenant product. This doc is the P0 path to close that gap without
forking the kernel.

## What is already there

| Layer | Behavior |
|-------|----------|
| Authz | `RecordScope` deny-by-default; empty dept subtree fails closed |
| Admin CRUD | Scope pushed into provider SQL when configured |
| Context | `ModuleContext.tenant: Option<TenantId>` exists |
| Agent runs | Artifact keys can be tenant-prefixed (`run/{tenant}/…`) |
| Host mode | `FORGE_TENANT_MODE=off\|required` → `PermissionPolicy::enforce_tenant_id()` |
| Vocabulary | Identity attr `tenant` (`TENANT_ATTR`); row field `tenant_id` (`TENANT_ID_FIELD`); Capability/Assistant read the same attr |
| Sample | `orders.tenant_id` column + field (AND-filtered when mode is `required`) |
| Identity admin | Users and departments isolated by the `tenant` attr in `required` mode (below) |
| SPA projection | `GET /auth/me` includes `tenant_mode: "off"\|"required"` (host flag, not a user attr) |
| AI control plane | Client `tenant_id` is cleared when `off`; in `required` non-`*` actors are bound to `attrs.tenant` (global writes need `*`) |
Threat model: [`docs/security/THREAT-MODEL.md`](../security/THREAT-MODEL.md) § Tenant / row scope.

### AI control plane split (required mode)

Connections, credentials, deployments, prompts, and rate-limit policies are **shared
platform configuration**: every tenant reads them, so wiring them requires the `*`
wildcard in `required` mode (`403 platform_admin_required` otherwise). Tenant admins
write only tenant-scoped route overrides and budgets: saving a route under their
tenant id creates/updates that tenant's override while the global route is
untouched; editing a global budget is refused instead of re-scoping it. The
overview endpoint filters effective routes and budget counters to the session
tenant plus global rows.

## Canonical vocabulary

| Concept | Key | Owner |
|---------|-----|-------|
| Actor claim | identity / account attr `tenant` (`forge_kernel::TENANT_ATTR`) | Admin session, AI, payment admin, Capability/Assistant |
| Row isolation | column / AdminResource field `tenant_id` (`TENANT_ID_FIELD`) | AdminRuntime `enforce_tenant_id`, business modules |
| C-end binding | `FORGE_MEMBER_TENANT` (+ optional request header) | Member public auth → `forge_members.tenant_id` |
| Single-tenant fallback | `SINGLE_TENANT_ID` (`default`) | Host default when mode is off / no header; never a substitute for a missing required attr |

### Tenant id shape

A tenant id is **1–64 lowercase ASCII letters, digits, `-` or `_`**, starting with a
letter or digit (`forge_kernel::core::validate_tenant_id`). The same rule is enforced
before an id reaches an object key, identity attribute, member header, AI route/budget
scope, payment or storage filter. Invalid values fail closed as `tenant_invalid`
(`400` on request input, `403` on session/admin input). This keeps `run/{tenant}/…`
object-key prefixes and per-tenant budgets from being rewritten by a stored value.

Tenant **creation** does not ask operators for an id: `POST /admin/tenants` generates
a `t-<10 hex>` identifier when `id` is omitted, and the Admin UI never exposes an id
field. Tooling may still pass an explicit id (same shape rules) for automation.

Capability invocation reads the same `tenant` attr as Admin (not a parallel `forge.tenant_id`).
Model tool arguments that name `tenant` / `tenant_id` are stripped before invoke.

Customer-assistant bearer tokens issued by an external system may carry a `tenant`
claim; when present it must satisfy the same shape and becomes the run/assistant scope.
Multi-tenant customer deployments must include it — an absent claim means the
single-tenant bucket.


## Tenant registry and platform console

`forge_tenants` is the deployment tenant registry (`id`, `name`, `status`,
`description`, timestamps). Platform operators (`*`) manage it at
**System → Tenants** (`/admin/tenants`):

- create/update require a canonical id; `id` is immutable after create;
- **disable** is the soft control: it revokes non-platform sessions in that
  tenant and the login endpoint rejects disabled tenants (`403 tenant_disabled`;
  `*` operators keep console access); user and department provisioning also
  refuses the tenant;
- **delete** is allowed only when no users or departments reference it, and the
  deployment `default` tenant cannot be disabled or deleted. Business/member rows
  are not scanned by the guard: prefer **disable** for live tenants;
- listing returns user/department counts so deletion risk is visible.

Identity rows still carry the canonical `tenant` attr; creating a user or
department in an unknown tenant auto-registers the registry row, so the console
stays complete for legacy data.

### Platform tenant context

The Admin header exposes a tenant switcher only to `*` actors in
`FORGE_TENANT_MODE=required`. The browser sends `x-forge-admin-tenant: <id>`;
the auth middleware validates it and writes the `tenant_context` identity attr
for wildcard actors (ignored for everyone else).

- **All tenants** (no header): cross-tenant reads for system users/departments,
  monitor/member/storage/AI surfaces and business Admin CRUD;
- **selected tenant**: every scoped read/list/write is constrained to that
  tenant; new rows are stamped from the context. A platform operator that has
  not selected a tenant falls back to their own tenant on identity writes and
  must select a tenant before creating business rows.

Tenant admins never see the switcher and remain confined to their own tenant.
AI purpose-route/budget writes stay explicit: the console pre-fills the selected
tenant, and clearing the tenant field writes global configuration (context only
scopes reads).

## Isolation grades (pick one per deployment)

1. **Dept scope (default)** — single org, `dept_id` / `dept_scope` attrs. Good for
   internal Admin. Not enough for multi-customer SaaS.
2. **Tenant attribute (recommended next)** — require identity attr `tenant` on every
   Admin list/get when `FORGE_TENANT_MODE=required`; store `tenant_id` on business
   rows; policy AND-filters `tenant_id = identity.tenant`. Fail closed when the
   attr is missing (scope becomes `None`).
3. **Schema / DB per tenant** — out of tree; host owns connection routing. Modules
   stay tenant-agnostic via `Executor` injection.

## Author checklist (tenant-mode Profile)

1. Set `FORGE_TENANT_MODE=required` (host interpret; fail closed).
2. Login / session must bind `tenant` into identity attrs. Missing attr fails
   closed (`RecordScope::None`) — the host **does not** invent `"default"`.
3. Every business `AdminResourceSpec` declares a `tenant_id` field (read-only on
   forms) and provider columns include it. Host boot preflight fails when
   `FORGE_TENANT_MODE=required` and a business resource omits the field **and**
   is not listed in `FORGE_TENANT_UNSCOPED_ALLOW` (exact id or trailing-`.`
   prefix). Allowlisted resources boot with a warning and are treated as
   single-tenant: no tenant filter and no tenant stamping (single-tenant risk).
   Core prefixes (`system.` / `monitor.` / `storage.` / `messaging.` / `task.` /
   `integrations.`) plus exact AI Admin resource ids (`ai_connection`, …) are
   built-in. AI keeps handler-owned isolation via those exact ids.
4. Jobs / outbox payloads carry `tenant_id`; workers rebuild `ModuleContext` before
   handlers.
5. Tests: cross-tenant list/get/update return empty / 404 / forbidden — never data.
   Unit coverage for the identity boundary:
   `cargo test -p forge-module-system --test tenant_scope` plus the
   `required_mode_*` handler tests in `routes/users.rs` / `routes/system.rs`.

## Admin identity isolation (tenant mode)

The system Module closes one `TenantScope` into its handler state at boot, from
the same host setting: `RouteMountInput.tenant_scoped = config.tenant_mode ==
TenantMode::Required`. Handlers never read the mode themselves.

| Surface | `off` | `required` |
|---------|-------|------------|
| Users list | every account | filtered by the actor's `tenant` **before** paging, so `total` and page windows are tenant-correct (search included) |
| User create | no stamp | `tenant` stamped server-side; a payload naming a different tenant is `403 tenant_mismatch` |
| User update / delete / password reset | by id | cross-tenant target is `404` (reported before the builtin/last-super guards, so probing learns nothing) |
| User `dept_id` | free | must name a department of the actor's tenant, else `404` — the dept subtree becomes the account's row scope. Only a **changed** assignment is validated, so a stored legacy value is not re-checked on an unrelated edit |
| Departments | all rows | `forge_depts.tenant_id` filtered on list, stamped on save, cross-tenant read/write/delete `404` |
| Dept parent | free | must name an existing department of the actor's tenant, else `400 dept.parent.invalid` (off mode: existence only) — the parent link is what the subtree and every holder's data scope resolve from. Only a **changed** parent is validated, so a legacy parent is not re-checked on a rename |
| Dept delete | row only | also strips the id from every role's `dept_ids` and re-materializes those holders (`remove_dept_from_roles` + `resync_role_holders`) |
| Roles / menus writes | ordinary operator write | require the `*` wildcard (`403 platform_admin_required`) — shared configuration is visible to every tenant |
| Session without `tenant` attr | n/a | `403 tenant_required` (fail closed, never an implicit `"default"`) |

Rows created before tenant mode was enabled may have `tenant_id = NULL`; they are
visible and editable only with the mode `off`. Stamp them (or delete them) before
switching a live deployment to `required`. Sample seeds upsert `tenant_id` on
conflict so re-seed does not leave NULL stamps.

### Monitor + messaging isolation (required mode)

Same `TenantScope` as identity admin. Actor without `tenant` attr →
`403 tenant_required`. Cross-tenant targets → `404` (sessions kick) or omitted
from lists.

| Surface | Behavior when `required` |
|---------|--------------------------|
| Live sessions | List/kick only sessions whose user carries the actor tenant |
| Login logs | Page filtered to the actor tenant's `user_id`s; anonymous rows (`user_id` null) hidden |
| Dashboard | User/session/login aggregates scoped to the actor tenant; roles/menus counts stay deployment-wide (shared config) |
| Messaging audiences | `ModuleContext.tenant` stamped from session; `AudienceResolver` confines All/Users/Roles/Depts; campaign `audience_json._tenant` preserved for async fan-out |
| Members (Admin) | List/detail/lifecycle filtered by actor tenant; cross-tenant ids → `404` |
| Member sessions / pay | `MemberPrincipal.tenant_id` from `forge_members.tenant_id`; C-end payment ledger uses that tenant |
| Member registration | Default from `FORGE_MEMBER_TENANT`; optional `FORGE_MEMBER_TENANT_HEADER` (e.g. `x-forge-tenant`) overrides per request; uniqueness is per tenant |

Optional C-end header resolve: set `FORGE_MEMBER_TENANT_HEADER=x-forge-tenant`.
When unset/empty, the host default applies. With
`FORGE_MEMBER_TENANT_HEADER_REQUIRED=1` or `FORGE_TENANT_MODE=required`, a missing
header fails closed (`tenant_required`). `FORGE_MEMBER_TENANT_ALLOW` optionally
restricts accepted ids (`tenant_not_allowed`). Business samples (orders / CRM /
commerce / distribution / affiliate) declare `tenant_id`; commerce member orders
can only buy the member tenant's or global products, and merchant ledger /
settlement rows are tenant-scoped. `FORGE_TENANT_UNSCOPED_ALLOW`
is for exceptional single-tenant surfaces only.

### Ruling: the last super administrator is deployment-wide

The "last super administrator" guard (R12) counts super administrators across
**all** tenants, not per tenant. Consequences:

- a tenant may disable or demote its only super administrator while another
  tenant still has one (the deployment is never locked out);
- under the normal path the deployment can never lose its final super
  administrator — this is an application-level guard, not a database
  constraint, so it does not hold if rows (user roles / `status`) are edited
  directly in the DB, outside the handlers;
- the guard is skipped entirely when the target is not currently a super
  administrator, and the super-admin set is resolved with one
  `list_user_extras` pass (no per-user read).

Promoting a tenant-local administrator to platform administrator is therefore a
deployment-level decision: hand out a builtin role only when the operator should
see every tenant.

## Explicit non-goals (for now)

- Billing / seat quotas
- Cross-tenant “platform operator” UI (add later as a separate Profile)
- Automatic schema sharding

## Host sample

Two-tenant sample behind `FORGE_SEED_SAMPLES=1`:

| Piece | Value |
|-------|-------|
| Mode | `FORGE_TENANT_MODE=required` |
| Allowlist | builtins only (core prefixes + exact AI resource ids); no business samples |
| Users | `admin` with attr `tenant=default`; `tenant_b_admin` with `tenant=tenant-b` |
| Orders | `o1` → `tenant_id=default`; `o-tenant-b` → `tenant_id=tenant-b` |
| CRM | `c1` → `tenant_id=default`; `c-tenant-b` → `tenant_id=tenant-b` |
| Mall / distribution / affiliate | Admin resources declare `tenant_id`; capability writes stamp `ModuleContext.tenant` when present; `distribution.accrued` outbox carries optional `tenant_id` |

Evidence IT (soft-skips without Postgres):

```powershell
$env:FORGE_DATABASE_URL = "postgres://…"
cargo test -p forge-admin-server --test tenant_required_sample -- --nocapture
```

Asserts orders (`o1` / `o-tenant-b`) and, when the `crm` feature is on,
customers (`c1` / `c-tenant-b`).

## Evidence hooks

- Unit: scope filter tests in `forge-admin-runtime` (`RecordScope::And` + `enforce_tenant`)
- Product: orders sample Module declares `tenant_id` when host mode is on
- Host IT: `apps/forge-admin/server/tests/tenant_required_sample.rs`
