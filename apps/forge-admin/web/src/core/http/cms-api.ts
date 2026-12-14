import type { AdminApiHttpClient } from "@/core/http/admin-api";
import type { ListEnvelope } from "@/core/platform/types";

export type CmsContent = {
  id: string;
  kind: "page" | "banner" | "announcement";
  slug: string;
  title: string;
  body?: string | null;
  image_url?: string | null;
  link_url?: string | null;
  sort: number;
  status: string;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
  tenant_id?: string | null;
  version: number;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type CmsContentInput = {
  id?: string;
  kind: string;
  slug: string;
  title: string;
  body?: string | null;
  image_url?: string | null;
  link_url?: string | null;
  sort: number;
  status: string;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
};

function listQuery(query: Record<string, string | number | undefined>): string {
  const qs = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value == null || value === "") continue;
    if (key === "page" || key === "pageSize") {
      qs.set(`pagination[${key}]`, String(value));
    } else {
      qs.set(key, String(value));
    }
  }
  const text = qs.toString();
  return text ? `?${text}` : "";
}

export function createCmsApi(client: AdminApiHttpClient) {
  return {
    list: (query: { kind?: string; status?: string; q?: string; page?: number; pageSize?: number } = {}) =>
      client.get<ListEnvelope<CmsContent>>(`/admin/cms/content${listQuery(query)}`),
    save: (body: CmsContentInput) =>
      client.post<{ data: CmsContent }>("/admin/cms/content", body),
    setStatus: (id: string, status: string) =>
      client.post<{ data: CmsContent }>(
        `/admin/cms/content/${encodeURIComponent(id)}/status`,
        { status },
      ),
    remove: (id: string) =>
      client.del<{ ok: boolean }>(`/admin/cms/content/${encodeURIComponent(id)}`),
  };
}

export type CmsApi = ReturnType<typeof createCmsApi>;
