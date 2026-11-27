/**
 * Refine simple-rest + auth/access adapters for Forge golden-path.
 *
 * Wire with:
 *   dataProvider={forgeDataProvider("http://127.0.0.1:3010")}
 *   authProvider={forgeAuthProvider("http://127.0.0.1:3010")}
 *   accessControlProvider={forgeAccessProvider("http://127.0.0.1:3010")}
 *
 * Backend envelopes:
 *   list  → { data: T[], total: number }
 *   one   → { data: T }
 *   write → { data: T }
 *   access→ { can: boolean }
 */

type HttpError = Error & { statusCode?: number };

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
    const err: HttpError = new Error(await res.text());
    err.statusCode = res.status;
    throw err;
  }
  if (res.status === 204) return undefined as T;
  return (await res.json()) as T;
}

export function forgeDataProvider(apiUrl: string) {
  const resourcePath = (resource: string) => `/admin/${resource}`;

  return {
    getList: async ({ resource }: { resource: string }) => {
      const body = await request<{ data: unknown[]; total: number }>(
        apiUrl,
        resourcePath(resource),
      );
      return { data: body.data, total: body.total };
    },
    getOne: async ({
      resource,
      id,
    }: {
      resource: string;
      id: string | number;
    }) => {
      const body = await request<{ data: unknown }>(
        apiUrl,
        `${resourcePath(resource)}/${id}`,
      );
      return { data: body.data };
    },
    create: async ({
      resource,
      variables,
    }: {
      resource: string;
      variables: Record<string, unknown>;
    }) => {
      const body = await request<{ data: unknown }>(
        apiUrl,
        resourcePath(resource),
        { method: "POST", body: JSON.stringify({ data: variables }) },
      );
      return { data: body.data };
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
      const body = await request<{ data: unknown }>(
        apiUrl,
        `${resourcePath(resource)}/${id}`,
        { method: "PATCH", body: JSON.stringify({ data: variables }) },
      );
      return { data: body.data };
    },
    deleteOne: async ({
      resource,
      id,
    }: {
      resource: string;
      id: string | number;
    }) => {
      const body = await request<{ data: unknown }>(
        apiUrl,
        `${resourcePath(resource)}/${id}`,
        { method: "DELETE" },
      );
      return { data: body.data };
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
        body: JSON.stringify({ username, password, entry }),
      });
      localStorage.setItem("forge_token", body.token);
      return { success: true, redirectTo: "/" };
    },
    logout: async () => {
      try {
        await request(apiUrl, "/auth/logout", { method: "POST" });
      } catch {
        /* ignore */
      }
      localStorage.removeItem("forge_token");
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
    getIdentity: async () => request(apiUrl, "/auth/me"),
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
      resource: string;
      action: string;
    }) => {
      const mapped =
        action === "list" || action === "show"
          ? action
          : action === "create" ||
              action === "edit" ||
              action === "delete"
            ? action === "edit"
              ? "update"
              : action
            : action;
      const body = await request<{ can: boolean }>(
        apiUrl,
        `/admin/access?resource=${encodeURIComponent(resource)}&action=${encodeURIComponent(mapped)}`,
      );
      return { can: body.can };
    },
  };
}
