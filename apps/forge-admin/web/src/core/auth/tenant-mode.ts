import { useIdentity } from "@/core/auth/identity";
import type { Identity, TenantMode } from "@/core/platform/types";

export type { TenantMode };

/** Reserved tenant id when host mode is `single`. */
export const SINGLE_TENANT_ID = "default";

export function parseTenantMode(raw: unknown): TenantMode {
  return raw === "multi" ? "multi" : "single";
}

export function isPlatformAdmin(identity: Identity | null | undefined): boolean {
  if (identity?.is_platform_admin === true) return true;
  return Boolean(identity?.permissions?.includes("*"));
}

export function sessionTenantId(identity: Identity | null | undefined): string | undefined {
  const binding = identity?.tenant_binding as
    | { kind?: string; tenant_id?: string }
    | undefined;
  if (binding?.kind === "tenant" && binding.tenant_id?.trim()) {
    return binding.tenant_id.trim();
  }
  const value = identity?.attrs?.tenant?.trim();
  return value ? value : undefined;
}

export type TenantUiPolicy = {
  mode: TenantMode;
  /** Show tenant filters / override fields (platform admin in multi mode). */
  showTenantControls: boolean;
  /** Tenant id stamped on writes when the operator cannot choose. */
  implicitTenantId?: string;
  isPlatformAdmin: boolean;
};

/**
 * UI policy for tenant fields.
 *
 * - single → hide controls, stamp `default`
 * - multi + non-* → hide controls, stamp session tenant
 * - multi + * → show controls (cross-tenant / global config)
 */
export function resolveTenantUiPolicy(
  identity: Identity | null | undefined,
): TenantUiPolicy {
  const mode = parseTenantMode(identity?.tenant_mode);
  const platform = isPlatformAdmin(identity);
  if (mode === "single") {
    return {
      mode,
      showTenantControls: false,
      implicitTenantId: SINGLE_TENANT_ID,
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
  if (policy.mode === "single") {
    return policy.implicitTenantId ?? SINGLE_TENANT_ID;
  }
  if (policy.showTenantControls) {
    const value = requested?.trim();
    return value ? value : undefined;
  }
  return policy.implicitTenantId;
}
