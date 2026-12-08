import { describe, expect, it } from "vitest";
import { menuDefaults } from "@/admin/menu/model";
import {
  dirTreeOptions,
  emptyDraft,
  menuNodeToWrite,
  validateMenuDraft,
} from "../../src/pages/menus/menu-admin-model";

describe("menu-admin-model", () => {
  const rows = [
    menuDefaults({
      id: "dir",
      title: "Dir",
      menu_type: "dir",
      sort: 0,
    }),
    menuDefaults({
      id: "child",
      parent_id: "dir",
      title: "Child",
      menu_type: "dir",
      sort: 1,
    }),
    menuDefaults({
      id: "other",
      title: "Other",
      menu_type: "dir",
      sort: 2,
    }),
  ];

  it("excludes self and descendants from parent options", () => {
    const options = dirTreeOptions(rows, "dir");
    expect(JSON.stringify(options)).not.toContain('"dir"');
    expect(JSON.stringify(options)).not.toContain('"child"');
    expect(options.some((opt) => opt.value === "other")).toBe(true);
  });

  it("sends one complete MenuWrite on inline toggle", () => {
    const node = menuDefaults({
      id: "m",
      title: "M",
      menu_type: "menu",
      path: "/m",
      component_key: "m",
      sort: 1,
      enabled: true,
      owner_id: "forge.module.system",
    });
    const body = menuNodeToWrite({ ...node, enabled: false });
    expect(body).not.toHaveProperty("id");
    expect(body).not.toHaveProperty("owner_id");
    expect(body).not.toHaveProperty("admin_edited");
    expect(body.enabled).toBe(false);
  });

  it("rejects field combinations before submit", () => {
    const dirWithPath = {
      ...emptyDraft(),
      menu_type: "dir" as const,
      title: "X",
      path: "/x",
    };
    const menuWithLinkUrl = {
      ...emptyDraft(),
      menu_type: "menu" as const,
      title: "Y",
      path: "/y",
      component_key: "y",
      link_url: "https://example.com",
    };
    expect(validateMenuDraft(undefined, dirWithPath, rows)).toContain(
      "menu.dir.invalid_field",
    );
    expect(validateMenuDraft(undefined, menuWithLinkUrl, rows)).toContain(
      "menu.menu.invalid_field",
    );
  });
});
