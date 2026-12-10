import { createAccessProvider } from "@/core/access/access";
import { createAdminApiClient, type AdminApiClient } from "@/core/http/client";
import { AdminApiError } from "@/core/http/errors";
import { newIdempotencyKey } from "@/core/http/idempotency";
import { buildListQueryString } from "@/core/query/filters";
import { createAdminResourceRuntime } from "@/core/resources/runtime";
import { createSavedViewProvider } from "@/core/resources/saved-views";
import type {
  ConformanceFactory,
  ConformanceHarness,
} from "../spec/conformance";

export function createCoreConformanceHarness(
  client: AdminApiClient,
): ConformanceHarness {
  const access = createAccessProvider(client);
  const resources = createAdminResourceRuntime(client);
  const savedViews = createSavedViewProvider(client);

  return {
    async list(resource, opts = {}) {
      const hasOffset = opts.start != null || opts.limit != null;
      const qs = buildListQueryString(
        hasOffset
          ? {
              start: opts.start ?? 0,
              limit: opts.limit ?? 10,
              filters: opts.filters,
              sorters: opts.sorters,
              expand: opts.expand,
            }
          : {
              page: opts.page ?? 1,
              pageSize: opts.pageSize ?? 10,
              filters: opts.filters,
              sorters: opts.sorters,
              expand: opts.expand,
            },
      );
      return client.get(`/admin/${resource}${qs}`);
    },
    async getOne(resource, id) {
      const body = await client.get<{ data: unknown }>(
        `/admin/${resource}/${id}`,
      );
      return body.data;
    },
    async create(resource, variables) {
      const body = await client.post<{ data: Record<string, unknown> }>(
        `/admin/${resource}`,
        { data: variables },
        { idempotencyKey: newIdempotencyKey() },
      );
      return body.data;
    },
    async update(resource, id, variables, meta) {
      const headers: Record<string, string> = {};
      if (meta?.ifMatch) headers["If-Match"] = meta.ifMatch;
      const body = await client.patch<{ data: unknown }>(
        `/admin/${resource}/${id}`,
        { data: variables },
        { idempotencyKey: meta?.idempotencyKey, headers },
      );
      return body.data;
    },
    async deleteOne(resource, id) {
      const body = await client.del<{ data: unknown }>(`/admin/${resource}/${id}`);
      return body.data;
    },
    async deleteMany(resource, ids) {
      const body = await client.post<{ data: unknown }>(
        `/admin/${resource}/batch-delete`,
        { ids },
      );
      return body.data;
    },
    async customAction(resource, action, opts = {}) {
      const init = { idempotencyKey: opts.idempotencyKey };
      if (opts.recordId) {
        return client.post(
          `/admin/${resource}/${opts.recordId}/actions/${action}`,
          opts.input ?? {},
          init,
        );
      }
      return client.post(
        `/admin/${resource}/actions/${action}`,
        { ids: opts.ids ?? [], input: opts.input ?? {} },
        init,
      );
    },
    can: (resource, action) => access.can(resource, action),
    getMeta: () => resources.load(true),
    async createSavedView(body) {
      const row = await savedViews.create(body);
      return { id: row.id };
    },
    async updateSavedView(id, body) {
      const row = await savedViews.patch(id, body);
      return { id: row.id };
    },
    async deleteSavedView(id) {
      await savedViews.remove(id);
    },
  };
}

export const coreConformanceFactory: ConformanceFactory = ({
  fetchImpl,
  baseUrl,
  onUnauthorized,
}) =>
  createCoreConformanceHarness(
    createAdminApiClient({ fetchImpl, baseUrl, onUnauthorized }),
  );

export async function expectRejects(
  promise: Promise<unknown>,
  status?: number,
) {
  try {
    await promise;
    throw new Error("expected rejection");
  } catch (err) {
    if (err instanceof Error && err.message === "expected rejection") throw err;
    if (status != null) {
      if (!(err instanceof AdminApiError) || err.status !== status) {
        throw new Error(
          `expected AdminApiError status ${status}, got ${String(err)}`,
        );
      }
    }
  }
}
