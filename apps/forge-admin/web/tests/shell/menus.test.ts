import { describe, expect, it } from "vitest";
import { flattenMenus, toNavTree } from "@/admin/shell/menus";
import type { MenuNode } from "@/admin/shell/types";

function page(id: string, componentKey: string, path: string): MenuNode {
  return {
    id,
    title: id,
    path,
    component_key: componentKey,
    menu_type: "menu",
    sort: 1,
  };
}

describe("sidebar navigation", () => {
  it("keeps global utility pages out of the sider", () => {
    const nav = toNavTree(
      [
        page("business", "business", "/business"),
        page("profile", "profile", "/profile"),
        page("assistant", "ops.assistant", "/ops/assistant"),
      ],
      "zh-CN",
    );

    expect(nav.map((node) => node.path)).toEqual(["/business"]);
  });

  it("keeps the parent route on flattened pages for search context", () => {
    const flat = flattenMenus(
      [
        {
          id: "system",
          title: "系统",
          path: "/system",
          menu_type: "dir",
          sort: 1,
          children: [page("users", "system.users", "/system/users")],
        },
      ],
      { locale: "zh-CN" },
    );

    expect(flat).toMatchObject([
      {
        path: "/system/users",
        parentPath: "/system",
      },
    ]);
  });
});
