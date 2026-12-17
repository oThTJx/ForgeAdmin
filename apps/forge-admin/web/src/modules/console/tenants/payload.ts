export type TenantPayloadInput = {
  name: string;
  status: "active" | "disabled";
  description?: string;
  product_ids?: string[];
  admin_user_ids?: string[];
};

/**
 * Edit context: the row being edited, so an administrator set that is and stays
 * empty never travels as an explicit `[]` (the server refuses one).
 */
export type TenantPayloadContext =
  | { kind: "create" }
  | { kind: "edit"; currentAdminIds: string[] };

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
  context: TenantPayloadContext = { kind: "create" },
) {
  const multi = mode === "multi";
  const adminIds = normalizeIds(values.admin_user_ids);
  // An edit whose row has administrators always sends the full set: the server
  // reconciles removals from it. A legacy row with none sends the field only
  // once a set was picked, so a plain rename of it leaves the server's `None`
  // (an explicit `[]` would be refused as the last administrator).
  const sendsAdmins =
    context.kind === "create" ||
    context.currentAdminIds.length > 0 ||
    adminIds.length > 0;
  return {
    name: values.name.trim(),
    status: values.status,
    description: values.description?.trim() || null,
    // Both id lists are normalized the same way, so neither trusts the widget's
    // uniqueness on its own.
    product_ids: multi ? normalizeIds(values.product_ids) : [],
    // The administrator list is the **full** set: the server reconciles both
    // directions, so a holder left out loses its tenant system roles. A create
    // always sends it — a tenant is created with at least one administrator, in
    // both scope modes. An edit whose row has none sends the field only once a
    // set was picked, so a plain rename of it leaves the server's `None` (an
    // explicit `[]` would be refused as the last administrator).
    admin_user_ids: sendsAdmins ? adminIds : undefined,
  };
}
