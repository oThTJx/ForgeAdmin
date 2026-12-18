# ADR-036: Configuration scope is exclusive across deployment, tenant and product

Status: Accepted (2026-12-18)
Date: 2026-12-18

## Context

Business configuration now has three legitimate owners: the deployment
(platform self-use), one tenant, and one product instance of a tenant. Tables
that used to carry a nullable `tenant_id` therefore mixed three meanings in one
column. A "nearest scope wins" resolver reads well until it becomes an
entitlement leak: a product instance without its own row silently inherits the
tenant's configuration, and a tenant actor sees platform rows even though its
tenant is not the row owner — the row simply has no tenant.

The integration connection store
(`crates/modules/hosted/forge-module-integrations/src/vault.rs`) and the payment
binding/method store
(`crates/modules/hosted/forge-module-payment/src/config_scope.rs`) already model
this as an explicit enum. This ADR records the rule those enums enforce so new
tables do not re-open the question.

## Decision

1. A scoped row belongs to exactly one layer: `deployment` (platform self-use),
   `tenant` (`tenant_id` set), or `tenant_product` (`tenant_id` and
   `tenant_product_id` set). The layers never stack.
2. A product-instance value requires a tenant. Both column resolvers
   (`ConnectionScope::for_scope_columns`,
   `PaymentConfigScope::from_columns`) reject a product instance without
   `tenant_id`, so a caller can never relax a product scope into a tenant or
   deployment read.
3. There is no implicit cross-scope fallback. An operation names one scope and
   only that scope's rows are visible; a miss is a miss. Reading another layer
   requires explicitly naming that layer.
4. The database enforces the same rule with forced RLS
   (`apps/forge-admin/server/src/database/rls/migrations/0001_policies.sql`):
   the platform GUC sees only `scope = 'deployment'` rows; a tenant context sees
   only its own `tenant` rows and, when a product instance is pinned, only that
   instance's `tenant_product` rows. `forge_settings` uses a `scope` column with
   the same three branches and no fallback.
5. The product instance travels as a trusted execution value, not as a request
   header to be re-read: the kernel wraps the handler future in a task-local
   `TenantProductScope`
   (`crates/kernel/forge-kernel/src/core/tenant_context.rs`).
6. Credentials are references, not copies. A credential row stores a vault
   reference (`secret_ref`) that the server resolves at call time and derives
   server-side; a client-supplied reference is never trusted. Sharing therefore
   means pointing at the same referenced secret, not copying a secret into
   another scope's row
   (`crates/modules/hosted/forge-module-ai/src/admin_plane/credentials.rs`).

## Consequences

- Entitlement equals the rows stamped for the requested scope. No layer can be
  read "through" an absent row, so unassigning a product instance cannot expose
  the tenant's configuration.
- Scope is part of every store contract, so callers must hold the tenant and
  product-instance ids; the tenant-product id is not optional plumbing.
- New tables with `tenant_id` / `tenant_product_id` must be classified by the
  RLS installer; an unclassified table fails closed at boot rather than
  defaulting to a permissive policy.
- There is no "inherit from parent" convenience to add later without amending
  this ADR: inheritance would reintroduce exactly the ambiguity the three-scope
  enum removes.
