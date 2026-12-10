import type { AdminApiClient } from "@/core/http/client";
import type { AdminMetaResource } from "@/core/resources/meta-types";

export type SavedViewVisibility = "private" | "shared";

export type SavedView = {
  id: string;
  resource_id: string;
  name: string;
  visibility: SavedViewVisibility;
  columns: string[];
  filters?: unknown;
  sort?: string[];
  owner_user_id?: string | null;
  schema_version?: number;
};

export type SavedViewCreate = {
  resource_id: string;
  name: string;
  visibility?: SavedViewVisibility;
  columns: string[];
  filters?: unknown;
  sort?: string[];
};

export type SavedViewProvider = ReturnType<typeof createSavedViewProvider>;

/** Reject columns / filter fields the principal cannot see on the resource. */
export function validateSavedViewAgainstMeta(
  resource: AdminMetaResource,
  columns: string[],
  filterFields: string[] = [],
): { ok: true } | { ok: false; reason: string } {
  const allowed = new Set(resource.views.list);
  for (const col of columns) {
    if (!allowed.has(col)) {
      return { ok: false, reason: `column not allowed: ${col}` };
    }
  }
  const filterable = new Set(
    resource.filters.map((f) => f.field).concat(
      resource.fields.filter((f) => f.filterable).map((f) => f.key),
    ),
  );
  for (const field of filterFields) {
    if (!filterable.has(field) || !allowed.has(field)) {
      return { ok: false, reason: `filter field not allowed: ${field}` };
    }
  }
  return { ok: true };
}

function normalizeView(raw: Record<string, unknown>): SavedView {
  const visibility =
    raw.visibility === "shared" || raw.shared === true ? "shared" : "private";
  return {
    id: String(raw.id ?? ""),
    resource_id: String(raw.resource_id ?? ""),
    name: String(raw.name ?? ""),
    visibility,
    columns: Array.isArray(raw.columns) ? (raw.columns as string[]) : [],
    filters: raw.filters,
    sort: Array.isArray(raw.sort) ? (raw.sort as string[]) : [],
    owner_user_id: (raw.owner_user_id as string | null | undefined) ?? null,
    schema_version: typeof raw.schema_version === "number" ? raw.schema_version : undefined,
  };
}

export function createSavedViewProvider(client: AdminApiClient) {
  return {
    list(resourceId: string) {
      return client
        .get<{ data: Array<Record<string, unknown>> }>(
          `/admin/saved-views?resource=${encodeURIComponent(resourceId)}`,
        )
        .then((body) => (body.data ?? []).map(normalizeView));
    },
    create(input: SavedViewCreate, meta?: AdminMetaResource) {
      if (meta) {
        const check = validateSavedViewAgainstMeta(meta, input.columns);
        if (!check.ok) {
          return Promise.reject(new Error(check.reason));
        }
      }
      const payload = {
        ...input,
        visibility: input.visibility ?? "private",
      };
      return client
        .post<{ data: Record<string, unknown> }>("/admin/saved-views", payload)
        .then((body) => normalizeView(body.data ?? {}));
    },
    patch(id: string, patch: Partial<SavedViewCreate>, meta?: AdminMetaResource) {
      if (meta && patch.columns) {
        const check = validateSavedViewAgainstMeta(meta, patch.columns);
        if (!check.ok) {
          return Promise.reject(new Error(check.reason));
        }
      }
      return client
        .patch<{ data: Record<string, unknown> }>(
          `/admin/saved-views/${encodeURIComponent(id)}`,
          patch,
        )
        .then((body) => normalizeView(body.data ?? {}));
    },
    remove(id: string) {
      return client.del(`/admin/saved-views/${encodeURIComponent(id)}`);
    },
  };
}
