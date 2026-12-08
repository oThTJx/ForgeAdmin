import { describe, expect, it } from "vitest";
import * as runtimeExports from "@/admin/menu/runtime";
import {
  appendQuery,
  flattenMenus,
  menuTrail,
  toNavTree,
} from "@/admin/menu/runtime";
import { menuDefaults, type MenuNode } from "@/admin/menu/model";
import {
  availableIcons,
  ensureIconCollections,
  iconPrefix,
  resolveMenuIconId,
} from "@/components/icon-collections";

function menuNode(
  partial: Partial<MenuNode> & Pick<MenuNode, "id" | "path">,
): MenuNode {
  return menuDefaults({
    title: partial.id,
    menu_type: "menu",
    component_key: partial.id,
    sort: 1,
    ...partial,
  });
}

function linkNode(
  partial: Partial<MenuNode> & Pick<MenuNode, "id" | "path">,
): MenuNode {
  return menuDefaults({
    title: partial.id,
    menu_type: "link",
    link_url: "https://example.com",
    sort: 1,
    ...partial,
  });
}

describe("menu runtime", () => {
  it("keeps hidden routes in flat but removes them from nav", () => {
    const tree = [menuNode({ id: "hidden", path: "/hidden", visible: false })];
    expect(toNavTree(tree, "zh-CN")).toHaveLength(0);
    expect(flattenMenus(tree, { locale: "zh-CN" })).toHaveLength(1);
  });

  it("builds breadcrumb for iframe links", () => {
    const tree = [linkNode({ id: "outer", path: "/outer", iframe: true })];
    expect(menuTrail(tree, "/outer", "zh-CN")).toHaveLength(1);
  });

  it("does not guess icons from id/title/path", () => {
    expect("iconKeyFor" in runtimeExports).toBe(false);
  });

  it("promotes a single child when always_show is false", () => {
    const tree: MenuNode[] = [
      menuDefaults({
        id: "dir",
        title: "Dir",
        menu_type: "dir",
        always_show: false,
        sort: 1,
        children: [menuNode({ id: "only", path: "/only" })],
      }),
    ];
    const nav = toNavTree(tree, "zh-CN");
    expect(nav).toHaveLength(1);
    expect(nav[0]!.path).toBe("/only");
  });

  it("appends query params to internal paths and absolute urls", () => {
    expect(appendQuery("/biz", { a: "1" })).toBe("/biz?a=1");
    expect(appendQuery("https://example.com/x", { q: "y" })).toContain("q=y");
  });

  it("keeps parentPath on flattened pages for search context", () => {
    const flat = flattenMenus(
      [
        menuDefaults({
          id: "system",
          title: "系统",
          path: "/system",
          menu_type: "dir",
          sort: 1,
          children: [menuNode({ id: "users", path: "/system/users", component_key: "system.users" })],
        }),
      ],
      { locale: "zh-CN" },
    );
    expect(flat).toMatchObject([{ path: "/system/users", parentPath: "/system" }]);
  });

  it("hides utility pages when seed marks them invisible", () => {
    const nav = toNavTree(
      [
        menuNode({ id: "business", path: "/business" }),
        menuNode({ id: "profile", path: "/profile", visible: false }),
        menuNode({ id: "ops.assistant", path: "/ops/assistant", visible: false }),
      ],
      "zh-CN",
    );
    expect(nav.map((node) => node.path)).toEqual(["/business"]);
  });

  it("drops unknown component keys from flatten when isKnown is set", () => {
    const flat = flattenMenus(
      [menuNode({ id: "unknown", path: "/unknown", component_key: "nope" })],
      { locale: "zh-CN", isKnown: () => false },
    );
    expect(flat).toHaveLength(0);
  });
});

describe("menu icons", () => {
  it("loads ri/lucide collections and lists bare names", async () => {
    await ensureIconCollections(["ri", "lucide"]);
    const ri = availableIcons("ri");
    const lucide = availableIcons("lucide");
    expect(ri.length).toBeGreaterThan(100);
    expect(lucide.length).toBeGreaterThan(100);
    expect(ri.every((name) => !name.includes(":"))).toBe(true);
    expect(iconPrefix("ri:dashboard-line")).toBe("ri");
    expect(resolveMenuIconId(null)).toBe("ri:error-warning-line");
  });
});
