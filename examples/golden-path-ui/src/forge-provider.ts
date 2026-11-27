/**
 * Refine adapters for Forge golden-path (simple-rest + auth + access).
 */

type HttpError = Error & { statusCode?: number; message: string };

type ListParams = {
  resource: string;
  pagination?: { current?: number; pageSize?: number; mode?: string };
  sorters?: Array<{ field: string; order: "asc" | "desc" }>;
  filters?: Array<{ field: string; operator: string; value: unknown }>;
};

async function request<T>(
  baseUrl: string,
  path: string,
  init: RequestInit = {},
): Promise<T> {
  const token =
    typeof localStorage !== "undefined"
      ? localStorage.getItem("forge_token")
      : null;
  const headers = new Headers(init.headers);
  headers.set("Content-Type", "application/json");
  if (token) headers.set("Authorization", `Bearer ${token}`);

  const res = await fetch(`${baseUrl}${path}`, { ...init, headers });
  if (!res.ok) {
    let message = await res.text();
    try {
      const body = JSON.parse(message) as { error?: string; code?: string };
      message = body.error ?? body.code ?? message;
    } catch {
      /* keep text */
    }
    const err: HttpError = new Error(message || `HTTP ${res.status}`);
    err.statusCode = res.status;
    throw err;
  }
  if (res.status === 204) return undefined as T;
  return (await res.json()) as T;
}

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
      q.set(f.field, String(f.value));
    }
  }
  const s = q.toString();
  return s ? `?${s}` : "";
}

export function forgeDataProvider(apiUrl: string) {
  return {
    getList: async (params: ListParams) => {
      const body = await request<{ data: unknown[]; total: number }>(
        apiUrl,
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
      const body = await request<{ data: Record<string, unknown> }>(
        apiUrl,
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
      const body = await request<{ data: Record<string, unknown> }>(
        apiUrl,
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
      const body = await request<{ data: Record<string, unknown> }>(
        apiUrl,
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
      const body = await request<{ data: Record<string, unknown> }>(
        apiUrl,
        `${resourcePath(resource)}/${id}`,
        { method: "DELETE" },
      );
      return { data: body.data as never };
    },
    getApiUrl: () => apiUrl,
  };
}

export function forgeAuthProvider(apiUrl: string) {
  return {
    login: async ({
      username,
      password,
      entry,
    }: {
      username: string;
      password: string;
      entry?: string;
    }) => {
      const body = await request<{ token: string }>(apiUrl, "/auth/login", {
        method: "POST",
        body: JSON.stringify({
          username,
          password,
          entry: entry || undefined,
        }),
      });
      localStorage.setItem("forge_token", body.token);
      if (entry) localStorage.setItem("forge_entry", entry);
      return { success: true, redirectTo: "/" };
    },
    logout: async () => {
      try {
        await request(apiUrl, "/auth/logout", { method: "POST" });
      } catch {
        /* ignore */
      }
      localStorage.removeItem("forge_token");
      localStorage.removeItem("forge_entry");
      return { success: true, redirectTo: "/login" };
    },
    check: async () => {
      const token = localStorage.getItem("forge_token");
      if (!token) return { authenticated: false, redirectTo: "/login" };
      try {
        await request(apiUrl, "/auth/me");
        return { authenticated: true };
      } catch {
        return { authenticated: false, redirectTo: "/login" };
      }
    },
    getIdentity: async () => {
      const me = await request<{
        user_id?: string;
        id?: string;
        username?: string;
        name?: string;
        entry?: string;
        permissions?: string[];
      }>(apiUrl, "/auth/me");
      return {
        id: me.user_id ?? me.id ?? "me",
        name: me.username ?? me.name ?? "user",
        entry: me.entry ?? localStorage.getItem("forge_entry") ?? undefined,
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

export function forgeAccessProvider(apiUrl: string) {
  return {
    can: async ({
      resource,
      action,
    }: {
      resource?: string;
      action: string;
    }) => {
      if (!resource) return { can: true };
      // Audit is not an Admin Resource; gate by permission code.
      if (resource === "audit") {
        if (action !== "list" && action !== "show") return { can: false };
        try {
          const me = await request<{ permissions?: string[] }>(
            apiUrl,
            "/auth/me",
          );
          const perms = me.permissions ?? [];
          return {
            can: perms.includes("audit.read") || perms.includes("*"),
          };
        } catch {
          return { can: false };
        }
      }
      const mapped =
        action === "list" || action === "show"
          ? action
          : action === "create" || action === "edit" || action === "delete"
            ? action === "edit"
              ? "update"
              : action
            : action;
      try {
        const body = await request<{ can: boolean }>(
          apiUrl,
          `/admin/access?resource=${encodeURIComponent(resource)}&action=${encodeURIComponent(mapped)}`,
        );
        return { can: body.can };
      } catch {
        return { can: false };
      }
    },
  };
}
