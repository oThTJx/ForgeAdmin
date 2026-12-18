import { describe, expect, it } from "vitest";
import { buildMenuTree, menuDefaults } from "@/core/menu/model";
import {
  dirTreeOptions,
  emptyDraft,
  filterMenuTree,
  menuFieldForCode,
  menuDraftToWrite,
  menuNodeToWrite,
  toRoleTreeData,
  validateMenuDraft,
} from "../../src/modules/console/menus/menu-admin-model";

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
    expect(body.surface).toBe("control");
    expect(menuNodeToWrite({ ...node, surface: "base" }).surface).toBe("base");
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
    expect(menuFieldForCode("menu.parent.app_key_retired")).toBe("parent_id");
    expect(menuFieldForCode("menu.app.domain")).toBe("parent_id");
    expect(menuFieldForCode("menu.tab.conflict")).toBe("fixed_tab");
    expect(menuFieldForCode("menu.menu.invalid_field")).toBe("path");
    expect(menuFieldForCode("menu.menu.target_required")).toBe("component_key");
    expect(menuFieldForCode("menu.query.invalid")).toBe("query_params");
  });

  it("writes badge and query parameter switches into the menu payload", () => {
    const body = menuDraftToWrite({
      ...emptyDraft(),
      title: "Orders",
      menu_type: "menu",
      path: "/orders",
      component_key: "biz.orders",
      badge_dot: true,
      badge_text: "NEW",
      query_params: [{ key: "tab", value: "open" }],
    });

    expect(body.badge_dot).toBe(true);
    expect(body.badge_text).toBe("NEW");
    expect(body.query_params).toEqual({ tab: "open" });
  });

  it("rejects invalid and duplicate query parameter keys before submit", () => {
    const base = {
      ...emptyDraft(),
      title: "Orders",
      menu_type: "menu" as const,
      path: "/orders",
      component_key: "biz.orders",
    };

    expect(
      validateMenuDraft(
        undefined,
        {
          ...base,
          query_params: [{ key: "bad key", value: "1" }],
        },
        rows,
      ),
    ).toContain("menu.query.invalid");
    expect(
      validateMenuDraft(
        undefined,
        {
          ...base,
          query_params: [
            { key: "tab", value: "a" },
            { key: "tab", value: "b" },
          ],
        },
        rows,
      ),
    ).toContain("menu.query.invalid");
  });

  it("does not promote children of disabled role-tree directories", () => {
    const roleRows = [
      menuDefaults({
        id: "disabled-dir",
        title: "Disabled",
        menu_type: "dir",
        enabled: false,
        sort: 0,
      }),
      menuDefaults({
        id: "child",
        parent_id: "disabled-dir",
        title: "Child",
        menu_type: "menu",
        path: "/child",
        component_key: "child",
        sort: 1,
      }),
    ];

    expect(toRoleTreeData(roleRows, "en-US")).toEqual([]);
  });

  it("clears the edited English title while preserving other locales", () => {
    const body = menuDraftToWrite(
      {
        ...emptyDraft(),
        title: "用户",
        title_i18n_en: "   ",
        menu_type: "menu",
        path: "/users",
        component_key: "system.users",
      },
      { "en-US": "Users", "ja-JP": "ユーザー" },
    );

    expect(body.title_i18n).toEqual({
      "zh-CN": "用户",
      "ja-JP": "ユーザー",
    });
  });
});
