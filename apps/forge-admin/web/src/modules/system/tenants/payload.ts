export type TenantPayloadInput = {
  name: string;
  status: "active" | "disabled";
  description?: string;
  product_ids?: string[];
};

export function buildTenantPayload(
  values: TenantPayloadInput,
  mode: "single" | "multi",
) {
  return {
    name: values.name.trim(),
    status: values.status,
    description: values.description?.trim() || null,
    product_ids: mode === "multi" ? values.product_ids ?? [] : [],
  };
}
