import { api, API_URL } from "./api";
import { applyLocale, isLocale } from "./i18n";
import { fetchMe, invalidateMeCache } from "./session";

type HttpError = Error & { statusCode?: number; message: string };

type ListParams = {
  resource: string;
  pagination?: { current?: number; pageSize?: number };
  sorters?: Array<{ field: string; order: "asc" | "desc" }>;
  filters?: Array<{ field: string; operator: string; value: unknown }>;
};

function resourcePath(resource: string) {
  return `/admin/${resource}`;
}

function listQuery(params: ListParams): string {
  const q = new URLSearchParams();
  const page = params.pagination?.current ?? 1;
  const size = params.pagination?.pageSize ?? 10;
  const start = (page - 1) * size;
  q.set("_start", String(start));
  q.set("_end", String(start + size));
  const sorter = params.sorters?.[0];
  if (sorter) {
    q.set("_sort", sorter.field);
    q.set("_order", sorter.order);
  }
  for (const f of params.filters ?? []) {
    if (
      f.value !== undefined &&
      f.value !== null &&
      f.value !== "" &&
      (f.operator === "eq" || f.operator === "contains")
    ) {
      const key = f.operator === "contains" ? `${f.field}_contains` : f.field;
      q.set(key, String(f.value));
    }
  }
  const s = q.toString();
  return s ? `?${s}` : "";
}

export function forgeDataProvider() {
  return {
    getList: async (params: ListParams) => {
      const body = await api<{ data: unknown[]; total: number }>(
        `${resourcePath(params.resource)}${listQuery(params)}`,
      );
      return { data: body.data as never[], total: body.total };
    },
    getOne: async ({
      resource,
      id,
    }: {
      resource: string;
      id: string | number;
    }) => {
      const body = await api<{ data: Record<string, unknown> }>(
        `${resourcePath(resource)}/${id}`,
      );
      return { data: body.data as never };
    },
    create: async ({
      resource,
      variables,
    }: {
      resource: string;
      variables: Record<string, unknown>;
    }) => {
      const body = await api<{ data: Record<string, unknown> }>(
        resourcePath(resource),
        { method: "POST", body: JSON.stringify({ data: variables }) },
      );
      return { data: body.data as never };
    },
    update: async ({
      resource,
      id,
      variables,
    }: {
      resource: string;
      id: string | number;
      variables: Record<string, unknown>;
    }) => {
      const body = await api<{ data: Record<string, unknown> }>(
        `${resourcePath(resource)}/${id}`,
        { method: "PATCH", body: JSON.stringify({ data: variables }) },
      );
      return { data: body.data as never };
    },
    deleteOne: async ({
      resource,
      id,
    }: {
      resource: string;
      id: string | number;
    }) => {
      const body = await api<{ data: Record<string, unknown> }>(
        `${resourcePath(resource)}/${id}`,
        { method: "DELETE" },
      );
      return { data: body.data as never };
    },
    getApiUrl: () => API_URL,
  };
}

export function forgeAuthProvider() {
  return {
    login: async ({
      username,
      password,
      entry,
      captcha_id,
      captcha_code,
    }: {
      username: string;
      password: string;
      entry?: string;
      captcha_id?: string;
      captcha_code?: string;
    }) => {
      const body = await api<{ token: string }>("/auth/login", {
        method: "POST",
        body: JSON.stringify({
          username,
          password,
          entry: entry || undefined,
          captcha_id,
          captcha_code,
        }),
      });
      localStorage.setItem("forge_token", body.token);
      if (entry) localStorage.setItem("forge_entry", entry);
      invalidateMeCache();
      const me = await fetchMe().catch(() => null);
      if (me && isLocale(me.locale)) await applyLocale(me.locale, false);
      return { success: true, redirectTo: "/dashboard" };
    },
    logout: async () => {
      try {
        await api("/auth/logout", { method: "POST" });
      } catch {
        /* ignore */
      }
      localStorage.removeItem("forge_token");
      localStorage.removeItem("forge_entry");
      invalidateMeCache();
      return { success: true, redirectTo: "/login" };
    },
    check: async () => {
      const token = localStorage.getItem("forge_token");
      if (!token) return { authenticated: false, redirectTo: "/login" };
      try {
        const me = await fetchMe();
        if (isLocale(me.locale)) await applyLocale(me.locale, false);
        return { authenticated: true };
      } catch {
        invalidateMeCache();
        return { authenticated: false, redirectTo: "/login" };
      }
    },
    getIdentity: async () => {
      const me = await fetchMe();
      return {
        id: me.id ?? "me",
        name: me.username ?? "user",
        permissions: me.permissions ?? [],
      };
    },
    onError: async (error: HttpError) => {
      if (error.statusCode === 401) {
        return { logout: true, redirectTo: "/login" };
      }
      return { error };
    },
  };
}

export function forgeAccessProvider() {
  return {
    can: async ({
      resource,
      action,
    }: {
      resource?: string;
      action: string;
    }) => {
      if (!resource) return { can: true };
      if (resource === "audit") {
        try {
          const me = await fetchMe();
          const perms = me.permissions ?? [];
          return {
            can: perms.includes("audit.read") || perms.includes("*"),
          };
        } catch {
          return { can: false };
        }
      }
      const mapped =
        action === "edit"
          ? "update"
          : action === "list" || action === "show"
            ? action
            : action;
      try {
        const body = await api<{ can: boolean }>(
          `/admin/access?resource=${encodeURIComponent(resource)}&action=${encodeURIComponent(mapped)}`,
        );
        return { can: body.can };
      } catch {
        return { can: false };
      }
    },
  };
}
