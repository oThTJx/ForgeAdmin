import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it } from "vitest";
import {
  invalidateResourceLists,
  resourceListKey,
  resourceListPrefix,
} from "../../src/admin/query/resource-keys";

describe("resource query keys", () => {
  it("includes every response-changing list input", () => {
    const key = resourceListKey("orders", {
      page: 3,
      pageSize: 50,
      q: "paid",
      filters: { status: "paid", site: "hq" },
      sort: { field: "created_at", direction: "desc" },
      tree: false,
    });

    expect(key).toEqual([
      "admin",
      "resource-list",
      "orders",
      {
        page: 3,
        pageSize: 50,
        q: "paid",
        filters: { site: "hq", status: "paid" },
        sort: { field: "created_at", direction: "desc" },
        tree: false,
      },
    ]);
  });

  it("normalizes empty and unordered filters to one stable key", () => {
    const first = resourceListKey("orders", {
      page: 1,
      pageSize: 20,
      q: "",
      filters: { site: "hq", status: "paid" },
      tree: false,
    });
    const second = resourceListKey("orders", {
      page: 1,
      pageSize: 20,
      filters: { status: "paid", site: "hq" },
      tree: false,
    });

    expect(first).toEqual(second);
  });

  it("invalidates every page for one resource and leaves other resources alone", () => {
    const client = new QueryClient();
    client.setQueryData(
      resourceListKey("orders", { page: 1, pageSize: 20, tree: false }),
      { data: [], total: 0 },
    );
    client.setQueryData(
      resourceListKey("orders", { page: 2, pageSize: 20, tree: false }),
      { data: [], total: 0 },
    );
    client.setQueryData(
      resourceListKey("crm.leads", { page: 1, pageSize: 20, tree: false }),
      { data: [], total: 0 },
    );

    expect(resourceListPrefix("orders")).toEqual([
      "admin",
      "resource-list",
      "orders",
    ]);
    invalidateResourceLists(client, "orders");

    expect(
      client
        .getQueryCache()
        .findAll({ queryKey: resourceListPrefix("orders") }),
    ).toHaveLength(2);
    expect(
      client
        .getQueryCache()
        .findAll({ queryKey: resourceListPrefix("crm.leads") }),
    ).toHaveLength(1);
  });
});
