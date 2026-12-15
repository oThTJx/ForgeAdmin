export type TenantPayloadInput = {
  name: string;
  status: "active" | "disabled";
  description?: string;
  product_id?: string;
};

export function buildTenantPayload(
  values: TenantPayloadInput,
  mode: "single" | "multi",
) {
  return {
    name: values.name.trim(),
    status: values.status,
    description: values.description?.trim() || null,
    product_id: mode === "multi" ? values.product_id ?? null : null,
  };
}
