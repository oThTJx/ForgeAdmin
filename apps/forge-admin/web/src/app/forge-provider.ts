import {
  checkAccess,
  checkPermission,
  type Identity,
  type ListEnvelope,
  type LoginVars,
  type RecordEnvelope,
} from "@/core";
import {
  clearSessionHint,
  hasSessionHint,
  markSessionHint,
} from "@/core/auth/session-hint";
import { client } from "@/runtime/forge-client";
import { applyLocale, isLocale } from "@/core/i18n";
import { authApi } from "@/runtime/forge-client";
import { clearQueryCache } from "@/runtime/query-cache";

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
  for (const filter of params.filters ?? []) {
    if (
      filter.value !== undefined &&
      filter.value !== null &&
      filter.value !== "" &&
      (filter.operator === "eq" || filter.operator === "contains")
    ) {
      const key = filter.operator === "contains" ? `${filter.field}_contains` : filter.field;
      q.set(key, String(filter.value));
    }
  }
  const text = q.toString();
  return text ? `?${text}` : "";
}

export function forgeDataProvider() {
  return {
    getList: async (params: ListParams) => {
      const body = await client.get<ListEnvelope>(
        `${resourcePath(params.resource)}${listQuery(params)}`,
      );
      return { data: body.data as never[], total: body.total };
    },
    getOne: async ({ resource, id }: { resource: string; id: string | number }) => {
      const body = await client.get<RecordEnvelope>(`${resourcePath(resource)}/${id}`);
      return { data: body.data as never };
    },
    create: async ({
      resource,
      variables,
    }: {
      resource: string;
      variables: Record<string, unknown>;
    }) => {
      const body = await client.post<RecordEnvelope>(resourcePath(resource), { data: variables });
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
      const body = await client.patch<RecordEnvelope>(`${resourcePath(resource)}/${id}`, {
        data: variables,
      });
      return { data: body.data as never };
    },
    deleteOne: async ({ resource, id }: { resource: string; id: string | number }) => {
      const body = await client.del<RecordEnvelope>(`${resourcePath(resource)}/${id}`);
      return { data: body.data as never };
    },
    getApiUrl: () => client.baseUrl,
  };
}

async function syncLocale(me: Identity) {
  if (isLocale(me.locale)) await applyLocale(me.locale, false);
}

export function forgeAuthProvider() {
  return {
    login: async (vars: LoginVars) => {
      const res = await authApi.login(vars);
      if (res.mfa_required) {
        const err = new Error("mfa_required") as Error & {
          code?: string;
          pending_token?: string;
          factors?: string[];
        };
        err.code = "mfa_required";
        err.pending_token = res.pending_token;
        err.factors = res.factors;
        throw err;
      }
      markSessionHint();
      const me = await authApi.me().catch(() => null);
      if (me) await syncLocale(me);
      return { success: true, redirectTo: "/dashboard" };
    },
    logout: async () => {
      await authApi.logout();
      clearSessionHint();
      clearQueryCache();
      return { success: true, redirectTo: "/login" };
    },
    check: async () => {
      // Cold guest: skip /auth/me so the console stays clean on /login and deep links.
      if (!hasSessionHint()) {
        return { authenticated: false, redirectTo: "/login" };
      }
      try {
        const me = await authApi.me();
        await syncLocale(me);
        markSessionHint();
        return { authenticated: true };
      } catch {
        authApi.invalidateMe();
        clearSessionHint();
        clearQueryCache();
        return { authenticated: false, redirectTo: "/login" };
      }
    },
    getIdentity: async () => {
      const me = await authApi.me();
      return {
        id: me.id ?? "me",
        name: me.username ?? "user",
        permissions: me.permissions ?? [],
      };
    },
    onError: async (error: Error & { status?: number; statusCode?: number }) => {
      if (error.status === 401 || error.statusCode === 401) {
        clearSessionHint();
        clearQueryCache();
        return { logout: true, redirectTo: "/login" };
      }
      return { error };
    },
  };
}

export function forgeAccessProvider() {
  return {
    can: async ({ resource, action }: { resource?: string; action: string }) => {
      if (!resource) return { can: true };
      if (resource === "audit") {
        return { can: await checkPermission(client, "audit.read") };
      }
      return { can: await checkAccess(client, resource, action) };
    },
  };
}
