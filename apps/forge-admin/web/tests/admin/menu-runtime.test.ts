import { describe, expect, it } from "vitest";
import * as runtimeExports from "@/core/menu/runtime";
import {
  appendQuery,
  flattenMenus,
  menuTrail,
  toNavTree,
} from "@/core/menu/runtime";
import { menuDefaults, type MenuNode } from "@/core/menu/model";
import {
  availableIcons,
  ensureIconCollections,
  iconPrefix,
  resolveMenuIconId,
} from "@/ui/icon-collections";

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

  it("keeps redirect-only menus navigable so TabProvider can resolve them", () => {
    const tree = [
      menuNode({
        id: "home-redirect",
        path: "/home-redirect",
        component_key: null,
        redirect: "/dashboard",
      }),
    ];

    expect(flattenMenus(tree, { locale: "zh-CN" })).toMatchObject([
      { path: "/home-redirect", redirect: "/dashboard" },
    ]);
    expect(toNavTree(tree, "zh-CN")).toMatchObject([
      { path: "/home-redirect" },
    ]);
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
        menuNode({ id: "biz.mall", path: "/biz/mall" }),
        menuNode({ id: "profile", path: "/profile", visible: false }),
        menuNode({ id: "ops.assistant", path: "/ops/assistant", visible: false }),
      ],
      "zh-CN",
    );
    expect(nav.map((node) => node.path)).toEqual(["/biz/mall"]);
  });

  it("renders flat app menus and hosted dirs as first-level nav", () => {
    const tree: MenuNode[] = [
      menuNode({
        id: "biz.mall",
        path: "/biz/mall",
        component_key: "biz.mall",
        sort: 46,
      }),
      menuDefaults({
        id: "biz.distribution",
        title: "分销",
        menu_type: "dir",
        sort: 45,
        children: [
          menuNode({
            id: "biz.distribution.rules",
            path: "/biz/distribution",
            component_key: "biz.distribution",
          }),
        ],
      }),
      menuNode({
        id: "dashboard",
        path: "/dashboard",
        component_key: "dashboard",
        sort: 0,
      }),
      menuDefaults({
        id: "system",
        title: "身份与权限",
        menu_type: "dir",
        sort: 20,
        children: [
          menuNode({
            id: "system.users",
            path: "/system/users",
            component_key: "system.users",
          }),
        ],
      }),
    ];
    const nav = toNavTree(tree, "zh-CN");
    expect(nav.map((n) => n.key)).toEqual([
      "/biz/mall",
      "dir:biz.distribution",
      "/dashboard",
      "dir:system",
    ]);
  });

  it("removes disabled nodes and their descendants from flat and nav", () => {
    const tree = [
      menuDefaults({
        id: "disabled-dir",
        title: "Disabled",
        menu_type: "dir",
        enabled: false,
        sort: 1,
        children: [menuNode({ id: "child", path: "/disabled/child" })],
      }),
    ];

    expect(flattenMenus(tree, { locale: "zh-CN" })).toEqual([]);
    expect(toNavTree(tree, "zh-CN")).toEqual([]);
  });

  it("maps active_path into navigation and flat metadata", () => {
    const tree = [
      menuNode({
        id: "detail",
        path: "/detail",
        active_path: "/list",
      }),
    ];

    expect(toNavTree(tree, "zh-CN")[0]?.activePath).toBe("/list");
    expect(flattenMenus(tree, { locale: "zh-CN" })[0]?.activePath).toBe(
      "/list",
    );
  });

  it("carries badge configuration into navigation for directories and pages", () => {
    const tree = [
      menuDefaults({
        id: "ops",
        title: "Operations",
        menu_type: "dir",
        badge_dot: true,
        badge_text: "3",
        sort: 1,
        children: [
          menuNode({
            id: "jobs",
            path: "/ops/jobs",
            badge_text: "NEW",
          }),
        ],
      }),
    ];

    const nav = toNavTree(tree, "zh-CN");
    expect(nav[0]).toMatchObject({ badgeDot: true, badgeText: "3" });
    expect(nav[0]?.children?.[0]).toMatchObject({ badgeText: "NEW" });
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
