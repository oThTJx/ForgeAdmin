import type { Identity } from "@/core/platform/types";

/**
 * Tenant dimension of the session cache scope (menu tree, open tabs).
 *
 * Only the explicit `tenant_binding` of kind `tenant` names a tenant: that is
 * the sole tenant field `/admin/session` emits, so a flat `tenant_id` on the
 * projection is not a session fact and must not fork a cache scope. Products
 * are a separate dimension, so a tenant or product switch never reads the
 * other scope's entries.
 *
 * `tenant-mode.ts#sessionTenantId` is the request-stamping variant: it also
 * falls back to `attrs.tenant` and defaults single-mode masks to `default`.
 */
export function sessionScopeTenantId(
  identity: Identity | null | undefined,
): string | undefined {
  const binding = identity?.tenant_binding;
  if (binding?.kind === "tenant") {
    const bound = binding.tenant_id.trim();
    if (bound) return bound;
  }
  return undefined;
}
