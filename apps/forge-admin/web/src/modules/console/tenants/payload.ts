export type TenantPayloadInput = {
  name: string;
  status: "active" | "disabled";
  description?: string;
  product_ids?: string[];
  admin_user_ids?: string[];
  owner_email?: string;
  owner_name?: string;
  initial_password?: string;
  attachment_file_ids?: string[];
};

export type TenantPayloadContext =
  | { kind: "create" }
  | { kind: "edit"; currentAdminIds: string[] };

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
  const sendsAdmins =
    context.kind === "create" ||
    context.currentAdminIds.length > 0 ||
    adminIds.length > 0;
  const payload: Record<string, unknown> = {
    name: values.name.trim(),
    status: values.status,
    description: values.description?.trim() || null,
    product_ids: multi ? normalizeIds(values.product_ids) : [],
  };
  if (context.kind === "create") {
    payload.owner_email = (values.owner_email ?? "").trim().toLowerCase();
    if (values.owner_name?.trim()) payload.owner_name = values.owner_name.trim();
    if (values.initial_password?.trim()) {
      payload.initial_password = values.initial_password.trim();
    }
    const attachments = normalizeIds(values.attachment_file_ids);
    if (attachments.length > 0) payload.attachment_file_ids = attachments;
  } else {
    payload.admin_user_ids = sendsAdmins ? adminIds : undefined;
  }
  return payload;
}
