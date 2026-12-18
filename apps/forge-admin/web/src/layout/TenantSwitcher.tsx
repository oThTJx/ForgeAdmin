import { postLoginPath } from "@/core/auth/post-login-nav";
import { bumpSessionGeneration } from "@/core/auth/session-generation";
import { client } from "@/runtime/forge-client";
import type { Identity } from "@/core/platform/types";

/** Tenant switching belongs to the tenant domain only (multi-membership). */
export function shouldShowTenantSwitcher(identity: Identity | undefined): boolean {
  return identity?.domain === "tenant" && (identity.memberships?.length ?? 0) > 1;
}

type BindTenantResponse = {
  ok?: boolean;
  scope?: string;
  product_id?: string | null;
  product_selection_required?: boolean;
  tenant_binding?: { tenant_id?: string };
};

/**
 * Bind the session to another tenant through the existing protocol.
 *
 * Clears product scope and lands on tenant_base (`/tenant`) unless the
 * server explicitly requires the product picker.
 */
export async function switchTenant(tenantId: string): Promise<void> {
  const res = await client.post<BindTenantResponse>("/admin/session/tenant", {
    tenant_id: tenantId,
    global: false,
  });
  bumpSessionGeneration();
  window.location.assign(postLoginPath(res));
}
