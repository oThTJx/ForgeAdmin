import { describe, expect, it } from "vitest";
import { buildListQuery } from "@/core/query/filters";

describe("buildListQuery", () => {
  it("emits the canonical pagination, filter, and sorter keys", () => {
    const qs = buildListQuery({
      page: 2,
      pageSize: 20,
      q: "acme",
      filters: [
        { field: "title", operator: "contains", value: "acme" },
        { field: "qty", operator: "gte", value: 3 },
        { field: "site", operator: "in", value: ["a", "b"] },
      ],
      sorters: [{ field: "title", order: "desc" }],
    });
    expect(qs.get("pagination[page]")).toBe("2");
    expect(qs.get("pagination[pageSize]")).toBe("20");
    expect(qs.get("q")).toBe("acme");
    expect(qs.get("filters[0][field]")).toBe("title");
    expect(qs.get("filters[0][operator]")).toBe("contains");
    expect(qs.get("filters[0][value]")).toBe("acme");
    expect(qs.get("filters[1][operator]")).toBe("gte");
    expect(qs.get("filters[2][value]")).toBe('["a","b"]');
    expect(qs.get("sorters[0][field]")).toBe("title");
    expect(qs.get("sorters[0][order]")).toBe("desc");
    for (const rejected of ["_start", "_end", "_limit", "_sort", "_order", "expand", "meta"]) {
      expect(qs.has(rejected)).toBe(false);
    }
  });

  it("serializes dictionary filters as eq/contains", () => {
    const qs = buildListQuery({
      filters: { status: "active", name_contains: "acme" },
    });
    expect(qs.get("filters[0][field]")).toBe("status");
    expect(qs.get("filters[0][operator]")).toBe("eq");
    expect(qs.get("filters[1][field]")).toBe("name");
    expect(qs.get("filters[1][operator]")).toBe("contains");
  });

  it("rejects unsupported operators", () => {
    expect(() =>
      buildListQuery({
        filters: [{ field: "title", operator: "regex", value: "x" }],
      }),
    ).toThrow(/unsupported filter operator/);
  });
});
