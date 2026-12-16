import type { Identity } from "@/core/platform/types";

/**
 * Tenant dimension of the session cache scope (menu tree, open tabs).
 *
 * Precedence: an explicit `tenant_binding` of kind `tenant` wins; otherwise the
 * flat `tenant_id` projection some hosts and test doubles carry; otherwise no
 * tenant. Products are a separate dimension, so a tenant or product switch
 * never reads the other scope's entries.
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
  const flat = typeof identity?.tenant_id === "string" ? identity.tenant_id.trim() : "";
  return flat ? flat : undefined;
}
