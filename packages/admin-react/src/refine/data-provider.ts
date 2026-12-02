import {
  buildListQueryString,
  newIdempotencyKey,
  type AdminApiClient,
  type CrudFilter,
  type CrudSorter,
} from "@forge/admin-core";

type ListEnvelope = { data: unknown[]; total: number };
type RecordEnvelope = { data: unknown };

type ListParams = {
  resource: string;
  pagination?: { current?: number; pageSize?: number };
  sorters?: CrudSorter[];
  filters?: CrudFilter[];
  meta?: {
    expand?: string[];
    q?: string;
    [key: string]: unknown;
  };
};

function resourcePath(resource: string) {
  return `/admin/${resource}`;
}

/**
 * Refine-compatible data provider backed by `@forge/admin-core`.
 * Visual toolkits stay out of this package.
 */
export function createRefineDataProvider(client: AdminApiClient) {
  return {
    getList: async (params: ListParams) => {
      const page = params.pagination?.current ?? 1;
      const pageSize = params.pagination?.pageSize ?? 10;
      const start = (page - 1) * pageSize;
      const qs = buildListQueryString({
        start,
        limit: pageSize,
        sorters: params.sorters,
        filters: params.filters,
        expand: params.meta?.expand,
        q: typeof params.meta?.q === "string" ? params.meta.q : undefined,
      });
      const body = await client.get<ListEnvelope>(
        `${resourcePath(params.resource)}${qs}`,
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
      const body = await client.get<RecordEnvelope>(
        `${resourcePath(resource)}/${id}`,
      );
      return { data: body.data as never };
    },

    create: async ({
      resource,
      variables,
      meta,
    }: {
      resource: string;
      variables: Record<string, unknown>;
      meta?: { idempotencyKey?: string };
    }) => {
      const body = await client.post<RecordEnvelope>(
        resourcePath(resource),
        { data: variables },
        { idempotencyKey: meta?.idempotencyKey ?? newIdempotencyKey() },
      );
      return { data: body.data as never };
    },

    update: async ({
      resource,
      id,
      variables,
      meta,
    }: {
      resource: string;
      id: string | number;
      variables: Record<string, unknown>;
      meta?: { idempotencyKey?: string; ifMatch?: string };
    }) => {
      const headers: Record<string, string> = {};
      if (meta?.ifMatch) headers["If-Match"] = meta.ifMatch;
      const body = await client.patch<RecordEnvelope>(
        `${resourcePath(resource)}/${id}`,
        { data: variables },
        { idempotencyKey: meta?.idempotencyKey, headers },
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
      const body = await client.del<RecordEnvelope>(
        `${resourcePath(resource)}/${id}`,
      );
      return { data: body.data as never };
    },

    deleteMany: async ({
      resource,
      ids,
    }: {
      resource: string;
      ids: Array<string | number>;
    }) => {
      const body = await client.post<{ data: unknown }>(
        `${resourcePath(resource)}/batch-delete`,
        { ids: ids.map(String) },
      );
      return { data: body.data as never };
    },

    custom: async ({
      url,
      method,
      payload,
      meta,
    }: {
      url: string;
      method?: string;
      payload?: unknown;
      meta?: { idempotencyKey?: string };
    }) => {
      const verb = (method ?? "get").toUpperCase();
      const init = {
        idempotencyKey: meta?.idempotencyKey,
      };
      if (verb === "GET") {
        return { data: await client.get(url) };
      }
      if (verb === "POST") {
        return {
          data: await client.post(url, payload, init),
        };
      }
      if (verb === "PUT") {
        return { data: await client.put(url, payload, init) };
      }
      if (verb === "PATCH") {
        return { data: await client.patch(url, payload, init) };
      }
      if (verb === "DELETE") {
        return { data: await client.del(url, init) };
      }
      throw new Error(`unsupported custom method: ${method}`);
    },

    getApiUrl: () => client.baseUrl,
  };
}

export type RefineDataProvider = ReturnType<typeof createRefineDataProvider>;
