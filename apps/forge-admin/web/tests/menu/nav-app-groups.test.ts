import { describe, expect, it } from "vitest";
import type { MenuNode } from "@/core/menu/model";
import { toNavTree } from "@/core/menu/runtime";

function menu(id: string, appKey: string, path: string): MenuNode {
  return {
    id,
    title: id,
    menu_type: "menu",
    sort: 0,
    path,
    component_key: id,
    app_key: appKey,
    enabled: true,
    visible: true,
    keep_alive: true,
    iframe: false,
    fixed_tab: false,
    hide_tab: false,
    always_show: true,
    badge_dot: false,
  };
}

const titles: Record<string, string> = {
  "forge.app.mall": "商城",
  "forge.app.cms": "内容",
};

describe("nav app groups", () => {
  it("groups roots by application when a product spans several apps", () => {
    const nav = toNavTree(
      [menu("mall.orders", "forge.app.mall", "/biz/mall"), menu("content.cms", "forge.app.cms", "/content/cms")],
      "zh-CN",
      { groupApps: true, appTitleOf: (key) => titles[key] ?? key },
    );
    expect(nav.map((node) => node.title)).toEqual(["商城", "内容"]);
    expect(nav[0]?.children?.[0]?.path).toBe("/biz/mall");
  });

  it("keeps the sidebar flat for a single-application product", () => {
    const nav = toNavTree(
      [menu("mall.orders", "forge.app.mall", "/biz/mall")],
      "zh-CN",
      { groupApps: true, appTitleOf: (key) => titles[key] ?? key },
    );
    expect(nav).toHaveLength(1);
    expect(nav[0]?.path).toBe("/biz/mall");
  });
});
