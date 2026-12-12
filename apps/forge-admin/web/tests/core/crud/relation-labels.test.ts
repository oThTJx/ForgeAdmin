import { describe, expect, it, vi } from "vitest";
import {
  DEFAULT_RELATION_OPTION_LIMIT,
  loadRelationOptions,
  relationOptionLimit,
} from "@/core/crud/fields/async-select";
import { queryPolicy } from "@/core/query/policies";

const getMock = vi.fn(async () => ({ data: [] }));

vi.mock("@/core/crud/http", () => ({
  crudHttp: () => ({ get: getMock }),
}));

describe("relation option loading", () => {
  it("defaults the asyncSelect page size to 50", () => {
    expect(DEFAULT_RELATION_OPTION_LIMIT).toBe(50);
    expect(
      relationOptionLimit({
        type: "asyncSelect",
        endpoint: "/admin/roles",
      }),
    ).toBe(50);
    expect(
      relationOptionLimit({
        type: "asyncSelect",
        endpoint: "/admin/roles",
        limit: 120,
      }),
    ).toBe(120);
  });

  it("fetches with the configured limit", async () => {
    getMock.mockClear();
    await loadRelationOptions({
      type: "asyncSelect",
      endpoint: "/admin/depts",
    });
    expect(getMock).toHaveBeenCalledWith("/admin/depts?pagination[page]=1&pagination[pageSize]=50");

    getMock.mockClear();
    await loadRelationOptions({
      type: "asyncSelect",
      endpoint: "/admin/depts",
      limit: 80,
    });
    expect(getMock).toHaveBeenCalledWith("/admin/depts?pagination[page]=1&pagination[pageSize]=80");
  });

  it("uses the reference query policy for staleTime", () => {
    expect(queryPolicy.reference.staleTime).toBe(5 * 60_000);
  });
});
