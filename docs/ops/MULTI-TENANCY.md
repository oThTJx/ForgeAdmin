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
| Host mode | `FORGE_TENANT_MODE=off\|required` → `PermissionPolicy::enforce_tenant("tenant_id")` |
| Sample | `orders.tenant_id` column + field (AND-filtered when mode is `required`) |
| Identity admin | Users and departments isolated by the `tenant` attr in `required` mode (below) |

Threat model: [`docs/security/THREAT-MODEL.md`](../security/THREAT-MODEL.md) § Tenant / row scope.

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
   is not listed in `FORGE_TENANT_UNSCOPED_ALLOW` (exact id or trailing-dot
   prefix). Allowlisted resources boot with a warning (single-tenant risk).
   Core prefixes (`system.` / `monitor.` / `storage.` / `messaging.` / `task.` /
   `integrations.`) are built-in allowlist entries.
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

Rows created before tenant mode was enabled have `tenant_id = NULL`; they are
visible and editable only with the mode `off`. Stamp them (or delete them) before
switching a live deployment to `required`.

### 已知边界（本次隔离范围外）

The scope above covers **identity admin** (users, departments) and the
platform-admin write guard. The surfaces below are still deployment-wide; they
are **not** tenant-filtered yet:

| Surface | Entry points | What leaks |
|---------|--------------|------------|
| Live sessions | `GET /admin/sessions`, `DELETE /admin/sessions/{id}` (`system.monitor.access`) | lists and kicks every tenant's sessions |
| Login logs | `GET /admin/login-logs` (`system.monitor.access`) | usernames, IPs and outcomes of every tenant |
| Dashboard counts | `GET /admin/dashboard` (`system.monitor.access`) | aggregated user / order / message totals across tenants |
| Messaging audience `Audience::All` | campaign create/send | delivers to every tenant's users |

Until these carry a tenant filter, **do not grant them to tenant operators**: a
tenant admin holding `system.monitor.access` or campaign-send rights would read
or act on other tenants' data. Platform administrators (`*`) and single-tenant
(`off`) deployments are unaffected.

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
| Allowlist | CRM resources via `FORGE_TENANT_UNSCOPED_ALLOW=customers,contacts,opportunities,activities,products` (single-tenant references) |
| Users | `admin` with attr `tenant=default`; `tenant_b_admin` with `tenant=tenant-b` |
| Orders | `o1` → `tenant_id=default`; `o-tenant-b` → `tenant_id=tenant-b` |

Evidence IT (soft-skips without Postgres):

```powershell
$env:FORGE_DATABASE_URL = "postgres://…"
cargo test -p forge-admin-server --test tenant_required_sample -- --nocapture
```

Local evidence (2026-12-07): with a live Postgres `forge` database and
`FORGE_DATABASE_URL` set, `tenant_required_isolates_orders_across_two_tenants`
passed (default sees `o1`, tenant-b isolation holds).

## Evidence hooks

- Unit: scope filter tests in `forge-admin-runtime` (`RecordScope::And` + `enforce_tenant`)
- Product: orders sample Module declares `tenant_id` when host mode is on
- Host IT: `apps/forge-admin/server/tests/tenant_required_sample.rs`
