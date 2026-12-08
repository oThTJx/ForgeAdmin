import { describe, expect, it } from "vitest";
import { buildMenuTree, menuDefaults } from "@/admin/menu/model";
import {
  dirTreeOptions,
  emptyDraft,
  filterMenuTree,
  menuFieldForCode,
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

  it("filters the tree and keeps ancestors of matches", () => {
    const searchRows = [
      ...rows,
      menuDefaults({
        id: "leaf",
        parent_id: "child",
        title: "用户",
        title_i18n: { "zh-CN": "用户", "en-US": "Users" },
        menu_type: "menu",
        path: "/system/users",
        component_key: "system.users",
        permission: "system.user.view",
        sort: 0,
      }),
    ];
    const byPath = filterMenuTree(buildMenuTree(searchRows), "system.users");
    expect(byPath.tree).toHaveLength(1);
    expect(byPath.tree[0]?.id).toBe("dir");
    expect(byPath.tree[0]?.children[0]?.id).toBe("child");
    expect(byPath.tree[0]?.children[0]?.children[0]?.id).toBe("leaf");
    expect(byPath.expandKeys).toEqual(["child", "dir"]);

    const byI18n = filterMenuTree(buildMenuTree(searchRows), "users");
    expect(byI18n.tree[0]?.children[0]?.children[0]?.id).toBe("leaf");
  });

  it("returns an empty forest when nothing matches", () => {
    const filtered = filterMenuTree(buildMenuTree(rows), "no-such-menu");
    expect(filtered.tree).toEqual([]);
    expect(filtered.expandKeys).toEqual([]);
  });

  it("maps validation codes to draft fields", () => {
    expect(menuFieldForCode("menu.menu.required_path")).toBe("path");
    expect(menuFieldForCode("menu.parent.cycle")).toBe("parent_id");
    expect(menuFieldForCode("menu.tab.conflict")).toBe("fixed_tab");
    expect(menuFieldForCode("menu.menu.invalid_field")).toBe("path");
    expect(menuFieldForCode("menu.menu.target_required")).toBe("component_key");
    expect(menuFieldForCode("menu.query.invalid")).toBe("description");
  });
});
