import { client } from "@/runtime/forge-client";
import type { Identity } from "@/core/platform/types";

/** Tenant switching belongs to the tenant domain only (multi-membership). */
export function shouldShowTenantSwitcher(identity: Identity | undefined): boolean {
  return identity?.domain === "tenant" && (identity.memberships?.length ?? 0) > 1;
}

type BindTenantResponse = { ok?: boolean; tenant_binding?: { tenant_id?: string } };

/**
 * Bind the session to another tenant through the existing protocol.
 *
 * The product scope is tenant-specific, so a switch re-enters the product
 * picker with a full page load. Failures surface to the caller.
 */
export async function switchTenant(tenantId: string): Promise<void> {
  await client.post<BindTenantResponse>("/admin/session/tenant", {
    tenant_id: tenantId,
    global: false,
  });
  window.location.assign("/select-product");
}
