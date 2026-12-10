import { describe, expect, it } from "vitest";
import { buildListQuery } from "@/core/query/filters";

describe("buildListQuery", () => {
  it("emits exact nested Refine filter keys", () => {
    const qs = buildListQuery({
      start: 0,
      limit: 20,
      filters: [
        { field: "title", operator: "contains", value: "acme" },
        { field: "qty", operator: "gte", value: 3 },
        { field: "site", operator: "in", value: ["a", "b"] },
      ],
      sorters: [{ field: "title", order: "desc" }],
      expand: ["customer"],
    });
    expect(qs.get("_start")).toBe("0");
    expect(qs.get("_end")).toBe("20");
    expect(qs.get("filters[0][field]")).toBe("title");
    expect(qs.get("filters[0][operator]")).toBe("contains");
    expect(qs.get("filters[0][value]")).toBe("acme");
    expect(qs.get("filters[1][operator]")).toBe("gte");
    expect(qs.get("filters[2][value][0]")).toBe("a");
    expect(qs.get("filters[2][value][1]")).toBe("b");
    expect(qs.get("sorters[0][field]")).toBe("title");
    expect(qs.get("expand")).toBe("customer");
  });

  it("rejects unsupported operators", () => {
    expect(() =>
      buildListQuery({
        filters: [{ field: "title", operator: "regex", value: "x" }],
      }),
    ).toThrow(/unsupported filter operator/);
  });
});
