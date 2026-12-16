export type TenantPayloadInput = {
  name: string;
  status: "active" | "disabled";
  description?: string;
  product_ids?: string[];
  admin_user_ids?: string[];
};

/** Trim blanks and collapse duplicates, first occurrence wins. */
function normalizeIds(ids: string[] | undefined): string[] {
  const out: string[] = [];
  for (const raw of ids ?? []) {
    const id = raw.trim();
    if (!id || out.includes(id)) continue;
    out.push(id);
  }
  return out;
}

export function buildTenantPayload(
  values: TenantPayloadInput,
  mode: "single" | "multi",
) {
  const multi = mode === "multi";
  return {
    name: values.name.trim(),
    status: values.status,
    description: values.description?.trim() || null,
    product_ids: multi ? values.product_ids ?? [] : [],
    // The administrator list is the **full** set: the server reconciles both
    // directions, so a holder left out loses its tenant system roles. A
    // single-deployment tenant owns no product, hence no product-derived
    // administrator, and the server refuses an explicit empty list — the field
    // is omitted there instead.
    admin_user_ids: multi ? normalizeIds(values.admin_user_ids) : undefined,
  };
}
