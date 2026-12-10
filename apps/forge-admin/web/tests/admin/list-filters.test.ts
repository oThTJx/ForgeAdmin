import { describe, expect, it } from "vitest";
import { listFilterValues, listRequestFilters } from "@/core/query/list-filters";
import type { ColumnDef } from "@/core/resources/resource-registry";

const columns: ColumnDef[] = [
  { key: "title", editor: { type: "text" } },
  { key: "status", editor: { type: "select" } },
  { key: "price", editor: { type: "number" } },
  { key: "empty", editor: { type: "text" } },
];

describe("list filter mapping", () => {
  it("normalizes declared scalar values without dropping zero or false", () => {
    const filters = listFilterValues(columns, {
      title: "  acme  ",
      status: "active",
      price: 0,
      empty: "",
      current: 1,
      pageSize: 20,
    });
    expect(filters).toEqual({ title: "acme", status: "active", price: 0 });
  });

  it("uses contains only for text fields", () => {
    expect(
      listRequestFilters(columns, {
        title: "acme",
        status: "active",
        price: 0,
      }),
    ).toEqual({
      title_contains: "acme",
      status: "active",
      price: 0,
    });
  });
});
