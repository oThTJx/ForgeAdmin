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
    expect(getMock).toHaveBeenCalledWith("/admin/depts?pagination%5Bpage%5D=1&pagination%5BpageSize%5D=50");

    getMock.mockClear();
    await loadRelationOptions({
      type: "asyncSelect",
      endpoint: "/admin/depts",
      limit: 80,
    });
    expect(getMock).toHaveBeenCalledWith("/admin/depts?pagination%5Bpage%5D=1&pagination%5BpageSize%5D=80");
  });

  it("uses the reference query policy for staleTime", () => {
    expect(queryPolicy.reference.staleTime).toBe(5 * 60_000);
  });

  it("searches by keyword through q", async () => {
    getMock.mockClear();
    await loadRelationOptions(
      { type: "asyncSelect", endpoint: "/admin/users", labelField: "username" },
      { keyword: "  alice  " },
    );
    expect(getMock).toHaveBeenCalledWith(
      "/admin/users?pagination%5Bpage%5D=1&pagination%5BpageSize%5D=50&q=alice",
    );
  });

  it("resolves specific ids through an in filter", async () => {
    getMock.mockClear();
    await loadRelationOptions(
      { type: "asyncSelect", endpoint: "/admin/customers", valueField: "id" },
      { values: ["c1", "c2"] },
    );
    expect(getMock).toHaveBeenCalledWith(
      "/admin/customers?pagination%5Bpage%5D=1&pagination%5BpageSize%5D=2&filters%5Bid%5D%5Bin%5D=c1%2Cc2",
    );
  });
});
