import type { ProductOption } from "@/core/platform/types";

export type SessionScope = "control" | "tenant_base" | "product";

export type PostLoginNavInput = {
  scope?: SessionScope | string | null;
  product_id?: string | null;
  products?: ProductOption[];
  product_selection_required?: boolean;
  home_path?: string | null;
  must_change_password?: boolean;
};

/** True when bootstrap / invite requires a password change before admin APIs. */
export function mustChangePassword(res: PostLoginNavInput): boolean {
  return res.must_change_password === true;
}

/** True when the server requires the product picker (explicit switch only). */
export function shouldSelectProduct(res: PostLoginNavInput): boolean {
  return res.product_selection_required === true;
}

/**
 * Land by triple-shell scope:
 * - must_change_password → `/change-password`
 * - control → `/console`
 * - tenant_base → `/tenant`
 * - product → bound product `home_path` (fallback `/dashboard`)
 */
export function postLoginPath(res: PostLoginNavInput): string {
  if (mustChangePassword(res)) {
    return "/change-password";
  }
  if (shouldSelectProduct(res)) {
    return "/select-product";
  }
  switch (res.scope) {
    case "control":
      return "/console";
    case "tenant_base":
      return "/tenant";
    case "product": {
      const bound = (res.products ?? []).find(
        (product) => product.id === res.product_id,
      );
      return bound?.home_path || res.home_path || "/dashboard";
    }
    default: {
      // Legacy payloads without scope: keep prior product-home behaviour.
      const bound = (res.products ?? []).find(
        (product) => product.id === res.product_id,
      );
      return bound?.home_path || "/dashboard";
    }
  }
}
