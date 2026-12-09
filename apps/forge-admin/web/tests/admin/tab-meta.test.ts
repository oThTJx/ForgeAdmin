import { describe, expect, it } from "vitest";
import type { MenuItem } from "@/admin/menu/runtime";
import {
  fixedTabsFromFlat,
  resolveTabMeta,
  syncTabsMeta,
} from "../../src/shell/tabs-meta";
import { retainAllowedTabs } from "../../src/shell/tabs-ops";

function item(partial: Partial<MenuItem> & Pick<MenuItem, "path" | "title">): MenuItem {
  return {
    sort: 1,
    menuType: "menu",
    componentKey: partial.componentKey ?? partial.path.replace(/^\//, "").replaceAll("/", "."),
    visible: true,
    keepAlive: true,
    ...partial,
  };
}

describe("tab meta", () => {
  it("marks fixed tabs non-closable and home as affix", () => {
    const home = resolveTabMeta(
      item({ path: "/dashboard", title: "Home", componentKey: "dashboard" }),
      "/dashboard",
    );
    const fixed = resolveTabMeta(
      item({
        path: "/pinned",
        title: "Pinned",
        componentKey: "pinned",
        fixedTab: true,
        icon: "ri:pushpin-line",
      }),
      "/dashboard",
    );
    expect(home?.closable).toBe(false);
    expect(fixed?.closable).toBe(false);
    expect(fixed?.fixed).toBe(true);
    expect(fixed?.icon).toBe("ri:pushpin-line");
  });

  it("uses __iframe__ component key for iframe links", () => {
    const tab = resolveTabMeta(
      item({
        path: "/docs",
        title: "Docs",
        menuType: "link",
        iframe: true,
        linkUrl: "https://example.com",
        componentKey: undefined,
      }),
      "/dashboard",
    );
    expect(tab?.iframe).toBe(true);
    expect(tab?.component_key).toBe("__iframe__");
    expect(tab?.linkUrl).toBe("https://example.com");
  });

  it("drops fixed tabs when their menu is no longer allowed", () => {
    const tabs = [
      { path: "/dashboard", closable: false },
      { path: "/fixed", closable: false },
    ];
    expect(retainAllowedTabs(tabs, ["/dashboard"])).toEqual([
      { path: "/dashboard", closable: false },
    ]);
  });

  it("builds fixed tabs from flat and syncs titles", () => {
    const flat = [
      item({ path: "/dashboard", title: "Home", componentKey: "dashboard" }),
      item({
        path: "/pinned",
        title: "Pinned",
        componentKey: "pinned",
        fixedTab: true,
      }),
    ];
    const fixed = fixedTabsFromFlat(flat, "/dashboard");
    expect(fixed.map((tab) => tab.path)).toEqual(["/pinned"]);

    const synced = syncTabsMeta(
      [
        {
          path: "/pinned",
          title: "Old",
          component_key: "pinned",
          closable: false,
          hidden: false,
          fixed: true,
          keepAlive: true,
          iframe: false,
          badgeDot: false,
        },
      ],
      [
        item({
          path: "/pinned",
          title: "New",
          componentKey: "pinned",
          fixedTab: true,
          hideTab: true,
        }),
      ],
      "/dashboard",
    );
    expect(synced[0]?.title).toBe("New");
    expect(synced[0]?.hidden).toBe(true);
  });
});
