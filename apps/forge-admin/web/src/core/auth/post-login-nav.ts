import type { LoginAppOption, ProductOption } from "@/core/platform/types";

export type PostLoginNavInput = {
  app_key?: string | null;
  app_selection_required?: boolean;
  applications?: LoginAppOption[];
  product_id?: string | null;
  products?: ProductOption[];
  product_selection_required?: boolean;
};

/** True when the server requires the product picker (legacy app picker fallback). */
export function shouldSelectProduct(res: PostLoginNavInput): boolean {
  if (typeof res.product_selection_required === "boolean") {
    return res.product_selection_required;
  }
  return res.app_selection_required === true;
}

/**
 * Land on the bound product's home_path. Falls back to the legacy application
 * binding for deployments without a product catalog.
 *
 * Do not use `products[0]` alone: catalog order follows surface sort.
 */
export function postLoginPath(res: PostLoginNavInput): string {
  const products = res.products ?? [];
  if (res.product_id) {
    const bound = products.find((product) => product.id === res.product_id);
    return bound?.home_path || "/dashboard";
  }
  const apps = res.applications ?? [];
  const boundApp = res.app_key
    ? apps.find((app) => app.app_key === res.app_key)
    : undefined;
  return boundApp?.home_path || apps[0]?.home_path || "/dashboard";
}
