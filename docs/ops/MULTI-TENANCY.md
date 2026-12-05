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
2. Login / session must bind `tenant` into identity attrs (seed admin uses
   `default`; CompositeAuth fills `default` only when mode is required and missing).
3. Every `AdminResourceSpec` that holds customer data declares a `tenant_id` field
   (read-only on forms) and provider columns include it.
4. Jobs / outbox payloads carry `tenant_id`; workers rebuild `ModuleContext` before
   handlers.
5. Tests: cross-tenant list/get/update return empty / 404 / forbidden — never data.

## Explicit non-goals (for now)

- Billing / seat quotas
- Cross-tenant “platform operator” UI (add later as a separate Profile)
- Automatic schema sharding

## Evidence hooks

- Unit: scope filter tests in `forge-admin-runtime` (`RecordScope::And` + `enforce_tenant`)
- Product: orders sample Module declares `tenant_id` when host mode is on
