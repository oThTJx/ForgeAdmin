import type { ProductOption } from "@/core/platform/types";

export type PostLoginNavInput = {
  product_id?: string | null;
  products?: ProductOption[];
  product_selection_required?: boolean;
};

/** True when the server requires the product picker. */
export function shouldSelectProduct(res: PostLoginNavInput): boolean {
  return res.product_selection_required === true;
}

/**
 * Land on the bound product's home_path.
 *
 * Do not use `products[0]` alone: catalog order follows surface sort.
 */
export function postLoginPath(res: PostLoginNavInput): string {
  const bound = (res.products ?? []).find(
    (product) => product.id === res.product_id,
  );
  return bound?.home_path || "/dashboard";
}
