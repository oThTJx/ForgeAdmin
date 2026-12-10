import { describe, expect, it } from "vitest";
import { addSavedView, applySavedView, loadListViews } from "@/core/query/saved-view-state";
import { type AdminMetaResource } from "@/core/resources/meta-types";
import { validateSavedViewAgainstMeta } from "@/core/resources/saved-views";

const meta: AdminMetaResource = {
  id: "orders",
  owner_id: "",
  access_permission: "orders.access",
  fields: [
    {
      key: "title",
      kind: "text",
      list: "read_write",
      form: "read_write",
      detail: "read_write",
      filterable: true,
      sortable: true,
      searchable: true,
      exportable: true,
      importable: true,
    },
    {
      key: "secret",
      kind: "text",
      list: "hidden",
      form: "hidden",
      detail: "hidden",
      filterable: false,
      sortable: false,
      searchable: false,
      exportable: false,
      importable: false,
    },
  ],
  views: {
    list: ["title"],
    create: ["title"],
    edit: ["title"],
    detail: ["title"],
  },
  filters: [{ key: "by_title", field: "title" }],
  relations: [],
  actions: [],
  import_fields: ["title"],
  export_fields: ["title"],
};

describe("saved views", () => {
  it("rejects fields the current principal cannot use", () => {
    expect(validateSavedViewAgainstMeta(meta, ["title"]).ok).toBe(true);
    const badCol = validateSavedViewAgainstMeta(meta, ["secret"]);
    expect(badCol.ok).toBe(false);
    const badFilter = validateSavedViewAgainstMeta(meta, ["title"], ["secret"]);
    expect(badFilter.ok).toBe(false);
  });

  it("round-trips filters with a named view", () => {
    const state = {
      visible: ["title"],
      filters: { title: "acme", qty: 3, active: true },
      views: [],
    };
    const saved = addSavedView(state, "Large ACME orders");
    expect(saved.views[0].filters).toEqual(state.filters);

    const applied = applySavedView(
      { ...state, visible: ["status"], filters: {} },
      saved.views[0],
      ["title", "status"],
    );
    expect(applied.visible).toEqual(["title"]);
    expect(applied.filters).toEqual({
      title: "acme",
      qty: 3,
      active: true,
    });
  });

  it("drops malformed persisted filter values", () => {
    const storage = {
      getItem: () =>
        JSON.stringify({
          visible: ["title"],
          filters: { title: "acme", bad: { nested: true } },
          views: [
            {
              id: "v1",
              name: "Saved",
              visible: ["title"],
              filters: { qty: 2, bad: ["array"] },
            },
          ],
        }),
    };
    const loaded = loadListViews("orders", ["title", "qty"], storage);
    expect(loaded.filters).toEqual({ title: "acme" });
    expect(loaded.views[0].filters).toEqual({ qty: 2 });
  });
});
