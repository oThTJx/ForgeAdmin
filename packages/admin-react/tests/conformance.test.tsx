import {
  createAccessProvider,
  createAdminApiClient,
  createAdminResourceRuntime,
  createSavedViewProvider,
  newIdempotencyKey,
} from "@forge/admin-core";
import { describe, expect, it } from "vitest";
import {
  runAdminProviderConformance,
  type ConformanceFactory,
} from "../../admin-spec/tests/conformance";
import { createRefineDataProvider } from "../src/index";
import { AdminApiError } from "@forge/admin-core";

const reactFactory: ConformanceFactory = ({
  fetchImpl,
  baseUrl,
  onUnauthorized,
}) => {
  const client = createAdminApiClient({ fetchImpl, baseUrl, onUnauthorized });
  const data = createRefineDataProvider(client);
  const access = createAccessProvider(client);
  const resources = createAdminResourceRuntime(client);
  const savedViews = createSavedViewProvider(client);

  return {
    async list(resource, opts = {}) {
      const hasOffset = opts.start != null || opts.limit != null;
      if (hasOffset) {
        // Exercise core query encoding through Refine page conversion inverse.
        const start = opts.start ?? 0;
        const limit = opts.limit ?? 10;
        const page = Math.floor(start / limit) + 1;
        return data.getList({
          resource,
          pagination: { current: page, pageSize: limit },
          filters: opts.filters as never,
          sorters: opts.sorters,
          meta: { expand: opts.expand },
        });
      }
      return data.getList({
        resource,
        pagination: {
          current: opts.page ?? 1,
          pageSize: opts.pageSize ?? 10,
        },
        filters: opts.filters as never,
        sorters: opts.sorters,
        meta: { expand: opts.expand },
      });
    },
    async getOne(resource, id) {
      const result = await data.getOne({ resource, id });
      return result.data;
    },
    async create(resource, variables) {
      const result = await data.create({
        resource,
        variables,
        meta: { idempotencyKey: newIdempotencyKey() },
      });
      return result.data;
    },
    async update(resource, id, variables, meta) {
      const result = await data.update({
        resource,
        id,
        variables,
        meta,
      });
      return result.data;
    },
    async deleteOne(resource, id) {
      const result = await data.deleteOne({ resource, id });
      return result.data;
    },
    async deleteMany(resource, ids) {
      const result = await data.deleteMany({ resource, ids });
      return result.data;
    },
    async customAction(resource, action, opts = {}) {
      const url = opts.recordId
        ? `/admin/${resource}/${opts.recordId}/actions/${action}`
        : `/admin/${resource}/actions/${action}`;
      const result = await data.custom({
        url,
        method: "post",
        payload: opts.recordId
          ? (opts.input ?? {})
          : { ids: opts.ids ?? [], input: opts.input ?? {} },
        meta: { idempotencyKey: opts.idempotencyKey },
      });
      return result.data;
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
};

async function expectRejects(promise: Promise<unknown>, status?: number) {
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

describe("admin-react conformance", () => {
  it("passes the Admin provider contract", async () => {
    await runAdminProviderConformance(reactFactory, {
      equal: (actual, expected, message) =>
        expect(actual, message).toEqual(expected),
      deepEqual: (actual, expected, message) =>
        expect(actual, message).toEqual(expected),
      ok: (value, message) => expect(Boolean(value), message).toBe(true),
      rejects: expectRejects,
    });
  });
});
