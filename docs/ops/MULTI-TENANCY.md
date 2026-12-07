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
