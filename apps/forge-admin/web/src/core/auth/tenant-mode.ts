import { useIdentity } from "@/core/auth/identity";
import type { Identity, TenantMode } from "@/core/platform/types";

export type { TenantMode };

export function parseTenantMode(raw: unknown): TenantMode {
  return raw === "required" ? "required" : "off";
}

export function isPlatformAdmin(identity: Identity | null | undefined): boolean {
  return Boolean(identity?.permissions?.includes("*"));
}

export function sessionTenantId(identity: Identity | null | undefined): string | undefined {
  const value = identity?.attrs?.tenant?.trim();
  return value ? value : undefined;
}

export type TenantUiPolicy = {
  mode: TenantMode;
  /** Show tenant filters / override fields (platform admin in required mode). */
  showTenantControls: boolean;
  /** Tenant id stamped on writes when the operator cannot choose. */
  implicitTenantId?: string;
  isPlatformAdmin: boolean;
};

/**
 * UI policy for tenant fields.
 *
 * - off → hide controls, never send tenant_id
 * - required + non-* → hide controls, stamp session tenant
 * - required + * → show controls (cross-tenant / global config)
 */
export function resolveTenantUiPolicy(
  identity: Identity | null | undefined,
): TenantUiPolicy {
  const mode = parseTenantMode(identity?.tenant_mode);
  const platform = isPlatformAdmin(identity);
  if (mode === "off") {
    return {
      mode,
      showTenantControls: false,
      implicitTenantId: undefined,
      isPlatformAdmin: platform,
    };
  }
  if (platform) {
    return {
      mode,
      showTenantControls: true,
      implicitTenantId: undefined,
      isPlatformAdmin: true,
    };
  }
  return {
    mode,
    showTenantControls: false,
    implicitTenantId: sessionTenantId(identity),
    isPlatformAdmin: false,
  };
}

/** Bind host tenancy into page components. */
export function useTenantUiPolicy(): TenantUiPolicy {
  const { data: identity } = useIdentity();
  return resolveTenantUiPolicy(identity);
}

/**
 * Normalize a form/filter tenant before calling the API.
 * Returns `undefined` when the client must not send a tenant key.
 */
export function effectiveTenantForRequest(
  policy: TenantUiPolicy,
  requested?: string | null,
): string | undefined {
  if (policy.mode === "off") return undefined;
  if (policy.showTenantControls) {
    const value = requested?.trim();
    return value ? value : undefined;
  }
  return policy.implicitTenantId;
}
