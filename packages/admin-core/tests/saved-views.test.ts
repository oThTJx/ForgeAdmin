import { describe, expect, it } from "vitest";
import {
  validateSavedViewAgainstMeta,
  type AdminMetaResource,
} from "../src/index";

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
});
